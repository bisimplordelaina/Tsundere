//! Tải video Douyin về thư mục in/ (qua trang chia sẻ di động, không cần yt-dlp / cookie).
//!
//! Dùng:
//!   tsundere-tai LINK [LINK ...]
//!   tsundere-tai --file links.txt        (mỗi dòng 1 link, dòng bắt đầu bằng # bị bỏ qua)
//!   tsundere-tai                         (không tham số: hỏi dán link)
//!   tsundere-tai LINK --no-pause         (không đợi bấm Enter cuối cùng, dùng cho GitHub Actions)
//! Mọi thông báo được ghi thêm vào log.txt (thư mục hiện tại).
use clap::Parser;
use tsundere::tai_ho_dung_hieu_lam::*;
use std::io::BufRead;
use std::path::PathBuf;

#[derive(Parser, Debug)]
#[command(about = "Tải video Douyin về in/ (qua trang chia sẻ di động, không cần yt-dlp)")]
struct Args {
    /// Link video / link có modal_id / link rút gọn / đoạn chia sẻ / ID
    links: Vec<String>,
    /// File .txt, mỗi dòng 1 link (dòng bắt đầu bằng # bị bỏ qua)
    #[arg(long)]
    file: Option<String>,
    /// Thư mục lưu video
    #[arg(short, long, default_value = "in")]
    out: String,
    /// Không đợi bấm Enter ở cuối
    #[arg(long)]
    no_pause: bool,
}

fn read_links(args: &Args) -> Vec<String> {
    let mut items: Vec<String> = args.links.clone();
    if let Some(f) = &args.file {
        match std::fs::read(f) {
            Ok(b) => {
                let text = String::from_utf8_lossy(&b).into_owned();
                let text = text.trim_start_matches('\u{feff}');
                items.extend(
                    text.lines()
                        .map(|l| l.trim())
                        .filter(|l| !l.is_empty() && !l.starts_with('#'))
                        .map(|l| l.to_string()),
                );
            }
            Err(e) => say(&format!("Khong doc duoc {}: {}", f, e)),
        }
    }
    if items.is_empty() {
        say("Dan link Douyin (moi lan 1 link, Enter trong de bat dau tai):");
        let stdin = std::io::stdin();
        for line in stdin.lock().lines() {
            let ln = match line {
                Ok(l) => l.trim().to_string(),
                Err(_) => break,
            };
            if ln.is_empty() {
                break;
            }
            items.push(ln);
        }
    }
    items
}

fn run(args: &Args) -> i32 {
    let items = read_links(args);
    if items.is_empty() {
        say("Khong co link nao.");
        return 1;
    }
    let mut ids: Vec<String> = Vec::new();
    let mut bad = 0;
    for it in &items {
        match to_video_id(it) {
            Err(err) => {
                bad += 1;
                say(&format!("[BO QUA] {} -> {}", it.chars().take(80).collect::<String>(), err));
            }
            Ok(vid) => {
                if !ids.contains(&vid) {
                    ids.push(vid);
                }
            }
        }
    }
    if ids.is_empty() {
        return 1;
    }
    let out = PathBuf::from(&args.out);
    if let Err(e) = std::fs::create_dir_all(&out) {
        say(&format!("Khong tao duoc thu muc {}: {}", out.display(), e));
        return 1;
    }
    let ttwid = get_ttwid(20.0, 3);
    if ttwid.is_none() {
        say("[CANH BAO] khong xin duoc cookie ttwid, van thu tai (co the that bai).");
    }
    let mut ok = 0usize;
    for vid in &ids {
        say(&format!(">>> Tai video {}", vid));
        let r = (|| -> anyhow::Result<bool> {
            let (cands, title) = fetch_info(vid, ttwid.as_deref())?;
            let path = out.join(safe_name(&title, vid, Some(180), None, ""));
            if path.exists() {
                say(&format!("[BO QUA] da co file: {}", path.display()));
                return Ok(true);
            }
            let shown: String = title.chars().take(80).collect();
            say(&format!("    Tieu de: {}", if shown.is_empty() { "(khong co)" } else { shown.as_str() }));
            download_file(&cands, &path, 30.0)?;
            let mb = std::fs::metadata(&path)?.len() as f64 / 1048576.0;
            say(&format!("[OK] Da luu: {} ({:.1} MB)", path.display(), mb));
            Ok(true)
        })();
        match r {
            Ok(_) => ok += 1,
            Err(exc) => {
                say(&format!("[LOI] {}: {}", vid, exc));
                let msg = exc.to_string().to_lowercase();
                if msg.contains("403") || msg.contains("timed out") || msg.contains("tunnel") || msg.contains("connection") {
                    say("      Co the mang/IP bi Douyin chan. Thu: doi mang (4G/VPN Trung Quoc khong bat buoc), thu lai sau it phut.");
                }
            }
        }
    }
    let skipped = if bad > 0 { format!("; bo qua {} link", bad) } else { String::new() };
    say(&format!("Xong: {}/{} video, luu o {}{}", ok, ids.len(), args.out, skipped));
    if ok == ids.len() {
        0
    } else {
        1
    }
}

fn main() {
    let args = Args::parse();
    let log_ok = match std::fs::File::create("log.txt") {
        Ok(f) => {
            set_log(f);
            true
        }
        Err(_) => false,
    };
    let code = run(&args);
    if log_ok {
        say("\n(Thong bao o tren da luu vao: log.txt)");
    }
    if !args.no_pause {
        println!("\nBam Enter de dong cua so...");
        let mut s = String::new();
        let _ = std::io::stdin().read_line(&mut s);
    }
    std::process::exit(code);
}
