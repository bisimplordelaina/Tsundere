//! tsundere: bản Lightpanda của script Douyin, nói chuyện CDP trực tiếp qua websocket.
//!
//! Chạy:  tsundere link_unique.txt --workers 3 --lp-path ./lightpanda
use clap::Parser;
use tsundere::baka_noi_mang::{wait_port, Cdp, CdpError};
use tsundere::thu_gom_tsundere::Collector;
use tsundere::drive_dau_phai_vi_cau::Drive;
use tsundere::model_chu_ai_them::*;
use tsundere::viet_ra_cho_cau_thoi::save_report;
use tsundere::doc_giup_chu_khong_thich::{parse_input, resolve_input};
use tsundere::lam_het_roi_do_ngoc::{check, download_new_videos, CheckOpts, DlOpts, STOP};
use rand::Rng;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::Ordering;
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Parser, Debug)]
#[command(name = "tsundere", about = "Kiểm tra video mới nhất của các tài khoản Douyin (Lightpanda/CDP)")]
struct Args {
    /// File danh sách link (mặc định: link_unique* trong thư mục hiện tại)
    input: Option<String>,
    #[arg(short = 'o', long = "out", default_value = "hmph")]
    out: String,
    #[arg(long, default_value = "tsundere")]
    dir: String,
    #[arg(long, default_value_t = 0)]
    limit: usize,
    #[arg(long, default_value_t = 1)]
    start: usize,
    #[arg(long, default_value_t = 2)]
    workers: usize,
    /// giây tối thiểu mỗi tài khoản (mỗi luồng)
    #[arg(long, default_value_t = 3.0)]
    min_time: f64,
    #[arg(long, num_args = 2, default_values_t = [0.2, 0.5])]
    delay: Vec<f64>,
    /// giây chờ API bài đăng
    #[arg(long, default_value_t = 15.0)]
    timeout: f64,
    /// giới hạn THỜI GIAN QUÉT (giờ): quá hạn thì ngừng nhận tài khoản mới, lưu kết quả đã có
    #[arg(long, default_value_t = 12.0)]
    max_hours: f64,
    /// thoát lỗi (mã 2) nếu không kết nối được Google Drive
    #[arg(long)]
    require_drive: bool,
    #[arg(long, default_value = "time", value_parser = ["default", "time", "likes", "both"])]
    sort: String,
    #[arg(long)]
    only_video: bool,
    /// đường dẫn file lightpanda
    #[arg(long, default_value = "lightpanda")]
    lp_path: String,
    /// cổng đầu tiên (luồng k dùng port+k-1)
    #[arg(long, default_value_t = 9222)]
    port: u16,
    /// không tự bật lightpanda (bạn đã bật sẵn)
    #[arg(long)]
    no_spawn: bool,
    /// không tải kết quả lên Google Drive
    #[arg(long)]
    no_drive: bool,
    /// không xóa (vào thùng rác) file kết quả cũ trên Drive
    #[arg(long)]
    keep_old_drive: bool,
    /// tên thư mục trên Drive (chưa có thì tự tạo)
    #[arg(long, default_value = "tsundere")]
    drive_folder: String,
    /// file OAuth của Google
    #[arg(long, default_value = "credentials.json")]
    drive_creds: String,
    /// tải video mới nhất của mỗi tài khoản nếu CHƯA tải, đưa lên Drive/sandrone
    #[arg(long)]
    download_video: bool,
    /// thư mục lưu video trên máy
    #[arg(long, default_value = "tsundere/sandrone")]
    video_dir: String,
    /// số luồng tải video
    #[arg(long, default_value_t = 3)]
    dl_workers: usize,
    /// ngân sách thời gian tải video (phút)
    #[arg(long, default_value_t = 10.0)]
    dl_minutes: f64,
    /// tối đa N video mỗi lần chạy (0 = không giới hạn)
    #[arg(long, default_value_t = 0)]
    dl_max: usize,
    /// nơi video mới được đưa lên Drive: "video" = chỉ thư mục sandrone (mặc định); "both" = sandrone + copy sang srtpx/in
    #[arg(long, default_value = "video", value_parser = ["video", "both"])]
    dest: String,
    /// đường dẫn thư mục Drive nhận bản copy của video mới ('' = tắt). Chỉ tìm, không tạo
    #[arg(long, default_value = "srtpx/in")]
    srtpx_in: String,
    /// id thư mục srtpx/in (mặc định đọc biến SRTPX_IN_FOLDER_ID)
    #[arg(long, env = "SRTPX_IN_FOLDER_ID", default_value = "")]
    srtpx_in_id: String,
    /// tải cả video không liên quan Genshin (mặc định chỉ tải video có tag/tiêu đề Genshin)
    #[arg(long)]
    all_videos: bool,
    /// chỉ tải video đăng trong N giờ gần đây (mặc định 24 = 1 ngày; 0 = không giới hạn)
    #[arg(long, default_value_t = 24.0)]
    max_age_hours: f64,
}

fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

/// Mở kết nối CDP + tab mới tới Lightpanda ở `port`.
fn connect(port: u16, first: &mut bool, tag: &str) -> Option<Cdp> {
    let wait = if *first { 60.0 } else { 10.0 };
    if !wait_port(port, wait, &STOP) {
        println!("{}Không kết nối được lightpanda ở cổng {}", tag, port);
        return None;
    }
    *first = false;
    let mut cdp = match Cdp::connect(port) {
        Ok(c) => c,
        Err(e) => {
            println!("{}Không kết nối được lightpanda ở cổng {}: {}", tag, port, e);
            return None;
        }
    };
    if let Err(e) = cdp.open_page() {
        println!("{}Không mở được tab: {}", tag, e);
        return None;
    }
    Some(cdp)
}

fn run_check(
    cdp: &mut Cdp,
    col: &mut Collector,
    e: &Entry,
    opts: &CheckOpts,
    port: u16,
    first: &mut bool,
    tag: &str,
) -> Result<Row, CdpError> {
    match check(cdp, col, e, opts) {
        Err(CdpError::Closed(m)) => {
            if stopped() {
                return Err(CdpError::Closed(m));
            }
            match connect(port, first, tag) {
                Some(c) => *cdp = c,
                None => return Err(CdpError::Closed(m)),
            }
            check(cdp, col, e, opts)
        }
        other => other,
    }
}

fn error_row(e: &Entry, ex: &CdpError) -> Row {
    let mut row = Row::new(&e.url, &e.keyword, &e.name);
    row.status = ST_ERROR.to_string();
    row.note = format!("{}: {}", ex.name(), ex.message().chars().take(150).collect::<String>());
    row
}

fn main() {
    std::process::exit(real_main());
}

fn real_main() -> i32 {
    let args = Args::parse();
    let _ = ctrlc::set_handler(|| {
        STOP.store(true, Ordering::Relaxed);
        println!("\nĐã dừng theo yêu cầu.");
    });

    let scan_deadline = Instant::now() + Duration::from_secs_f64(args.max_hours * 3600.0);
    let input = match resolve_input(args.input.as_deref()) {
        Ok(p) => p,
        Err(m) => {
            eprintln!("{}", m);
            return 1;
        }
    };
    let entries = match parse_input(&input) {
        Ok(v) => v,
        Err(m) => {
            eprintln!("{}", m);
            return 1;
        }
    };
    let mut todo: Vec<(usize, Entry)> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (i + 1, e.clone()))
        .filter(|(i, _)| *i >= args.start)
        .collect();
    if args.limit > 0 {
        todo.truncate(args.limit);
    }
    if todo.is_empty() {
        eprintln!("Không có tài khoản nào để kiểm tra.");
        return 1;
    }
    let folder = PathBuf::from(&args.dir);
    if let Err(e) = std::fs::create_dir_all(&folder) {
        eprintln!("Không tạo được thư mục {}: {}", folder.display(), e);
        return 1;
    }
    let out_name = Path::new(&args.out)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| args.out.clone());
    let stamp = chrono::Local::now().format("%Y-%m-%d_%H-%M-%S");
    let txt_path = folder.join(format!("{}_{}.txt", out_name, stamp));
    let html_path = txt_path.with_extension("html");
    println!("Kết quả: {}", html_path.display());

    let mut drive = Drive::new(&args.drive_folder, &args.drive_creds);
    if !args.no_drive {
        drive.connect();
        if args.require_drive && !drive.ok {
            println!("::error::Không kết nối được Google Drive (token.json hết hạn/sai?). Dừng, không quét.");
            return 2;
        }
    }

    let total = todo.len();
    let queue: Mutex<VecDeque<(usize, usize, Entry)>> =
        Mutex::new(todo.iter().enumerate().map(|(n, (i, e))| (n + 1, *i, e.clone())).collect());
    let cache: Mutex<HashMap<String, Row>> = Mutex::new(HashMap::new());
    let procs: Mutex<Vec<Child>> = Mutex::new(Vec::new());
    let nw = args.workers.max(1).min(total);
    let opts = CheckOpts { timeout: args.timeout, only_video: args.only_video };
    let mut delay = args.delay.clone();
    delay.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let (dlo, dhi) = (delay[0], delay[delay.len() - 1]);
    let t_start = Instant::now();

    std::thread::scope(|s| {
        for w in 1..=nw {
            let (args, entries, queue, cache, procs, opts, txt_path) =
                (&args, &entries, &queue, &cache, &procs, &opts, &txt_path);
            s.spawn(move || {
                let port = args.port + (w as u16) - 1;
                let tag = format!("[L{}] ", w);
                if !args.no_spawn {
                    let port_s = port.to_string();
                    match Command::new(&args.lp_path)
                        .args(["serve", "--host", "127.0.0.1", "--port", port_s.as_str()])
                        .stdout(Stdio::null())
                        .stderr(Stdio::null())
                        .spawn()
                    {
                        Ok(c) => procs.lock().unwrap().push(c),
                        Err(e) => println!("{}Không chạy được {}: {}", tag, args.lp_path, e),
                    }
                }
                let mut col = Collector::new();
                let mut first = true;
                let mut cdp = match connect(port, &mut first, &tag) {
                    Some(c) => c,
                    None => return,
                };
                while !stopped() {
                    if Instant::now() > scan_deadline {
                        println!("{}Quá --max-hours, ngừng nhận tài khoản mới.", tag);
                        break;
                    }
                    let item = queue.lock().unwrap().pop_front();
                    let Some((n, idx, e)) = item else { break };
                    let _ = idx;
                    let t0 = Instant::now();
                    let mut row = match run_check(&mut cdp, &mut col, &e, opts, port, &mut first, &tag) {
                        Ok(r) => r,
                        Err(ex) => error_row(&e, &ex),
                    };
                    if row.status == ST_ERROR && row.note.contains("bài đăng") {
                        // lỗi thoáng qua: thử lại 1 lần
                        if let Ok(r2) = run_check(&mut cdp, &mut col, &e, opts, port, &mut first, &tag) {
                            row = r2;
                        }
                    }
                    row.author = row.nickname.clone(); // giữ lại tên tác giả (nickname) để hiển thị riêng
                    if row.status == ST_OK && !row.douyin_id.is_empty() {
                        row.nickname = row.douyin_id.clone(); // cột sao chép: hiển thị Douyin ID thay cho tên
                    }
                    row.seq = n;
                    row.total = total;
                    row.took = t0.elapsed().as_secs_f64();
                    {
                        let mut c = cache.lock().unwrap();
                        c.insert(e.url.clone(), row.clone());
                        save_report(entries, &c, txt_path, &args.sort);
                        println!("{}{}", tag, format_result(&row, now_epoch()));
                    }
                    if !queue.lock().unwrap().is_empty() {
                        let rnd = if dhi > dlo { rand::thread_rng().gen_range(dlo..dhi) } else { dlo };
                        let wait = rnd.max(args.min_time - t0.elapsed().as_secs_f64());
                        if wait > 0.0 {
                            std::thread::sleep(Duration::from_secs_f64(wait));
                        }
                    }
                }
                cdp.close();
            });
        }
    });

    for mut pr in procs.lock().unwrap().drain(..) {
        let _ = pr.kill();
        let _ = pr.wait();
    }
    let cache = cache.into_inner().unwrap();
    save_report(&entries, &cache, &txt_path, &args.sort);

    if drive.ok {
        if !drive.upload(&html_path) {
            // Upload lỗi thì TUYỆT ĐỐI không dọn: danh sách "file giữ lại" đang rỗng nên cleanup_old sẽ đẩy
            // cả kết quả tốt của lần trước vào thùng rác.
            println!("[Drive] Upload kết quả lỗi -> bỏ qua bước dọn file cũ.");
        } else {
            if !args.keep_old_drive && args.limit == 0 && args.start == 1 && !stopped() && !cache.is_empty() {
                let n_old = drive.cleanup_old(&out_name);
                if n_old > 0 {
                    println!("[Drive] Đã chuyển {} file kết quả cũ vào thùng rác.", n_old);
                }
            }
            println!("[Drive] Đã tải kết quả lên thư mục Drive: {}", args.drive_folder);
        }
    }
    if args.download_video && !stopped() {
        let rows: Vec<&Row> = entries.iter().filter_map(|e| cache.get(&e.url)).collect();
        let dl = DlOpts {
            video_dir: args.video_dir.clone(),
            workers: args.dl_workers,
            minutes: args.dl_minutes,
            max: args.dl_max,
            // chế độ "video": không copy sang srtpx/in (bỏ cả đường dẫn lẫn id, kể cả biến SRTPX_IN_FOLDER_ID)
            srtpx_in: if args.dest == "both" { args.srtpx_in.clone() } else { String::new() },
            srtpx_in_id: if args.dest == "both" { args.srtpx_in_id.clone() } else { String::new() },
            genshin_only: !args.all_videos,
            max_age_hours: args.max_age_hours,
        };
        download_new_videos(&rows, &dl, &mut drive);
    }
    println!(
        "\nXong {}/{} tài khoản trong {:.0} giây. Mở: {}",
        cache.len(),
        total,
        t_start.elapsed().as_secs_f64(),
        html_path.display()
    );
    if cache.is_empty() {
        // Mọi luồng đều không kết nối được lightpanda -> thoát lỗi để job không báo xanh.
        println!("::error::Không quét được tài khoản nào (lightpanda không chạy/không kết nối?).");
        return 1;
    }
    0
}
