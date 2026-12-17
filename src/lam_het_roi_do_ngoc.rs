//! Quét một tài khoản qua Lightpanda (CDP) và tải video mới lên Drive.
use crate::do_vo_dung_util::{detect_game, GAME_FOLDERS};
use crate::baka_noi_mang::{Cdp, CdpError};
use crate::thu_gom_tsundere::Collector;
use crate::drive_dau_phai_vi_cau::{Drive, Known};
use crate::model_chu_ai_them::*;
use crate::doc_giup_chu_khong_thich::{classify_page, parse_profile_html, summarize_posts};
use crate::tai_ho_dung_hieu_lam;
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// Ctrl+C -> báo mọi luồng dừng.
pub static STOP: AtomicBool = AtomicBool::new(false);

fn stopped() -> bool {
    STOP.load(Ordering::Relaxed)
}

pub struct CheckOpts {
    pub timeout: f64,
    pub only_video: bool,
}

/// Quét một tài khoản: mở trang chia sẻ di động, chờ API bài đăng, lấy bài MỚI NHẤT.
pub fn check(cdp: &mut Cdp, col: &mut Collector, e: &Entry, opts: &CheckOpts) -> Result<Row, CdpError> {
    let mut row = Row::new(&e.url, &e.keyword, &e.name);
    if e.sec_uid.is_empty() {
        row.status = ST_ERROR.to_string();
        row.note = "bản Lightpanda chỉ nhận link /user/<sec_uid> (không tìm theo từ khóa)".to_string();
        return Ok(row);
    }
    let sec = e.sec_uid.clone();
    row.sec_uid = sec.clone();
    row.match_label = "Link trực tiếp".to_string();
    row.confident = true;
    col.reset();
    cdp.events.clear();
    let nav_url = format!("https://m.douyin.com/share/user/{}{}", sec, MOBILE_QS);
    match cdp.call_with("Page.navigate", json!({"url": nav_url}), true, 30.0) {
        Err(CdpError::Closed(m)) => return Err(CdpError::Closed(m)),
        _ => {} // hết giờ/lỗi điều hướng: vẫn chờ dữ liệu
    }
    let mut data: Option<Value> = None;
    let t0 = Instant::now();
    while t0.elapsed().as_secs_f64() < opts.timeout && !stopped() {
        cdp.pump(0.1)?;
        col.ingest(cdp.take_events());
        col.drain(cdp);
        for (url, dt) in &col.posts {
            if url.contains("/aweme/post/") && url.contains(&sec) && dt.get("aweme_list").is_some() && dt.is_object() {
                data = Some(dt.clone());
                break;
            }
        }
        if data.is_some() || col.verify_required {
            break;
        }
    }
    if col.verify_required && data.is_none() {
        row.status = ST_ERROR.to_string();
        row.note = "Douyin yêu cầu captcha (Lightpanda không giải được)".to_string();
        return Ok(row);
    }
    let html = cdp.get_html()?;
    let hint = parse_profile_html(&html, &sec);
    row.nickname = hint.nickname;
    row.douyin_id = hint.douyin_id;
    row.followers = hint.followers;
    let data = match data {
        Some(d) => d,
        None => {
            match classify_page(&html) {
                Some((st, why)) => {
                    row.status = st.to_string();
                    row.note = why;
                }
                None => {
                    row.status = ST_ERROR.to_string();
                    row.note = "Không nhận được danh sách bài đăng (Lightpanda chưa chạy được JS của trang?)".to_string();
                }
            }
            return Ok(row);
        }
    };
    let empty: Vec<Value> = Vec::new();
    let list = data.get("aweme_list").and_then(Value::as_array).unwrap_or(&empty);
    let info = match summarize_posts(list, opts.only_video) {
        Some(i) => i,
        None => {
            row.status = ST_NO_VIDEO.to_string();
            row.note = "Danh sách bài đăng trống".to_string();
            return Ok(row);
        }
    };
    row.status = ST_OK.to_string();
    row.latest_ts = info.ts;
    row.kind = info.kind;
    row.aweme_id = info.aweme_id;
    row.desc = info.desc;
    row.likes = info.likes;
    row.shares = info.shares;
    row.saves = info.saves;
    if row.nickname.is_empty() {
        row.note = "không lấy được tên tài khoản".to_string();
    }
    Ok(row)
}

// ------------------------------------------------------------------------- tải video mới
pub struct DlOpts {
    pub video_dir: String,
    pub workers: usize,
    pub minutes: f64,
    pub max: usize,
    pub srtpx_in: String,
    pub srtpx_in_id: String,
    /// chỉ tải video nhận ra là Genshin / HSR / ZZZ
    pub genshin_only: bool,
    /// bỏ qua video đăng quá N giờ (0 = không giới hạn)
    pub max_age_hours: f64,
}

#[derive(Default)]
struct Counts {
    ok: usize,
    fail: usize,
    late: usize,
    in_ok: usize,
    in_fail: usize,
    skip: usize,
}

/// (tên file, nội dung) của file txt đi kèm video: "<ID Douyin> <đăng mấy phút/giờ trước> | <số tim>".
fn info_parts(rw: &Row, aid: &str) -> (String, String) {
    let ago = if rw.latest_ts > 0 { fmt_ago(now_epoch() - rw.latest_ts as f64) } else { "không rõ giờ đăng".to_string() };
    let likes = if rw.likes >= 0 { rw.likes.to_string() } else { "không rõ".to_string() };
    let id: String = rw
        .douyin_id
        .trim()
        .chars()
        .filter(|c| !matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') && !c.is_control())
        .collect();
    let name = format!("{} {} | {}.txt", if id.is_empty() { aid } else { id.as_str() }, ago, likes);
    (name, format!("{} | {}\n", ago, likes))
}

/// Giờ đăng video dạng RFC 3339 (rỗng nếu không rõ).
fn post_time(rw: &Row) -> String {
    chrono::DateTime::from_timestamp(rw.latest_ts, 0)
        .filter(|_| rw.latest_ts > 0)
        .map(|t| t.to_rfc3339())
        .unwrap_or_default()
}

fn cut(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

/// Với video mới nhất của mỗi tài khoản: cái nào CHƯA tải thì tải về (tên = tác giả - tiêu đề đầy đủ [ID]) và
/// đưa lên Drive (thư mục con theo game: sandrone / hsr / zzz). "Đã tải" = đã có file trên Drive mang aweme_id đó (hoặc có trong video_dir).
pub fn download_new_videos(rows: &[&Row], opts: &DlOpts, drive: &mut Drive) {
    let mut order: Vec<String> = Vec::new();
    let mut cands: HashMap<String, &Row> = HashMap::new();
    let now = crate::do_vo_dung_util::now_unix();
    let mut too_old = 0usize;
    for r in rows {
        if r.status == ST_OK && !r.aweme_id.is_empty() && r.kind == "video" && !cands.contains_key(&r.aweme_id) {
            if opts.max_age_hours > 0.0 && r.latest_ts > 0 && now - (r.latest_ts as f64) > opts.max_age_hours * 3600.0 {
                too_old += 1;
                continue;
            }
            cands.insert(r.aweme_id.clone(), *r);
            order.push(r.aweme_id.clone());
        }
    }
    println!(
        "\n[VIDEO] {} video mới nhất (bỏ qua bài ảnh; bỏ {} video đăng quá {} giờ). Kiểm tra cái nào chưa tải ...",
        cands.len(),
        too_old,
        opts.max_age_hours
    );
    if cands.is_empty() {
        return;
    }
    let vdir = PathBuf::from(&opts.video_dir);
    if let Err(e) = std::fs::create_dir_all(&vdir) {
        println!("[VIDEO] Không tạo được thư mục {}: {}", vdir.display(), e);
        return;
    }
    // thư mục Drive theo đúng thứ tự GAME_FOLDERS (rỗng = không dùng được Drive)
    let mut folder_ids: Vec<String> = Vec::new();
    let mut known: HashMap<String, Known> = HashMap::new();
    let mut folder_of: HashMap<String, usize> = HashMap::new(); // video đã có đang nằm ở thư mục nào
    let mut in_id: Option<String> = None;
    if drive.ok {
        let read = (|| -> anyhow::Result<()> {
            for (i, name) in GAME_FOLDERS.iter().enumerate() {
                let f = drive.video_folder(name)?;
                for (aid, info) in drive.known_ids(&f)? {
                    folder_of.insert(aid.clone(), i);
                    known.insert(aid, info);
                }
                folder_ids.push(f);
            }
            Ok(())
        })();
        if let Err(ex) = read {
            folder_ids.clear();
            known.clear();
            println!("[VIDEO] Không đọc được Drive ({}) -> chỉ so với file trong {}", cut(&ex.to_string(), 120), vdir.display());
        }
        if !folder_ids.is_empty() && (!opts.srtpx_in_id.is_empty() || !opts.srtpx_in.is_empty()) {
            if !opts.srtpx_in_id.is_empty() {
                in_id = Some(opts.srtpx_in_id.clone());
            } else {
                match drive.find_path(&opts.srtpx_in) {
                    Ok(v) => in_id = v,
                    Err(ex) => println!("[VIDEO] Không tìm được {} trên Drive: {}", opts.srtpx_in, cut(&ex.to_string(), 120)),
                }
            }
            let label = if !opts.srtpx_in.is_empty() { opts.srtpx_in.clone() } else { opts.srtpx_in_id.clone() };
            if in_id.is_some() {
                println!("[VIDEO] Video mới sẽ vào cả thư mục 'video' lẫn {}.", label);
            } else {
                println!(
                    "[VIDEO] CẢNH BÁO: không thấy thư mục {} trên Drive (token chỉ có quyền drive.file nên chỉ \
thấy thư mục do chính chương trình tạo) -> video mới CHỈ vào thư mục 'video'.",
                    opts.srtpx_in
                );
            }
        }
        if let Some(inid) = &in_id {
            // copy bù những video đã lên 'video' nhưng lần trước copy sang srtpx/in bị lỗi
            for (aid, info) in &known {
                if info.srtpx == "pending" {
                    match drive.copy_to_srtpx(&info.id, inid, &info.name) {
                        Ok(()) => println!("[VIDEO] Copy bù sang srtpx/in: {}", cut(&info.name, 60)),
                        Err(ex) => println!("[VIDEO] Copy bù lỗi {}: {}", aid, cut(&ex.to_string(), 150)),
                    }
                }
            }
        }
    } else {
        println!(
            "[VIDEO] Chưa nối Drive: chỉ so với file trong {} (máy ảo GitHub mỗi lần là máy mới -> sẽ tải lại tất cả).",
            vdir.display()
        );
    }
    let mut have_local: HashSet<String> = HashSet::new();
    let name_re = regex::Regex::new(r"\[(\d{15,20})\]\.mp4$").unwrap();
    if let Ok(rd) = std::fs::read_dir(&vdir) {
        for ent in rd.flatten() {
            let n = ent.file_name().to_string_lossy().into_owned();
            if let Some(m) = name_re.captures(&n) {
                have_local.insert(m[1].to_string());
            }
        }
    }
    let mut todo: Vec<String> = order
        .iter()
        .filter(|a| !known.contains_key(*a) && !have_local.contains(*a))
        .cloned()
        .collect();
    let skipped = cands.len() - todo.len();
    if opts.max > 0 {
        todo.truncate(opts.max);
    }
    if todo.is_empty() {
        println!("[VIDEO] Không có video mới. Đã có từ trước: {}.", skipped);
        update_info_files(drive, &folder_ids, &folder_of, &order, &cands, opts.workers);
        return;
    }
    println!("[VIDEO] Cần tải {} video mới (đã có từ trước: {}).", todo.len(), skipped);

    let ttwid = tai_ho_dung_hieu_lam::get_ttwid(20.0, 3);
    let deadline = Instant::now() + Duration::from_secs_f64(opts.minutes * 60.0);
    let counts = Mutex::new(Counts::default());
    let drive_m = Mutex::new(drive); // client Drive không an toàn đa luồng -> khoá khi dùng
    let next = AtomicUsize::new(0);
    let nworkers = opts.workers.max(1).min(todo.len());

    let job = |aid: &str| {
        if stopped() || Instant::now() > deadline {
            counts.lock().unwrap().late += 1;
            return;
        }
        let r: anyhow::Result<()> = (|| {
            let (urls, title) = tai_ho_dung_hieu_lam::fetch_info(aid, ttwid.as_deref())?; // tiêu đề ĐẦY ĐỦ lấy từ trang chia sẻ
            let rw = cands[aid];
            // tiêu đề trước, không nhận ra thì xét thêm mô tả
            let game = detect_game(&title).or_else(|| detect_game(&rw.desc));
            if opts.genshin_only && game.is_none() {
                counts.lock().unwrap().skip += 1;
                println!("[VIDEO] BỎ QUA (không phải Genshin/HSR/ZZZ) {}", cut(&title, 60));
                return Ok(());
            }
            let game = game.unwrap_or(0); // --all-videos: không nhận ra thì vào sandrone
            let author = crate::do_vo_dung_util::first_non_empty(&[rw.author.as_str(), rw.nickname.as_str(), rw.douyin_id.as_str()])
                .trim()
                .to_string();
            let path: PathBuf = vdir.join(tai_ho_dung_hieu_lam::safe_name(&title, aid, Some(180), None, &author));
            tai_ho_dung_hieu_lam::download_file(&urls, &path, 30.0)?;
            let mb = std::fs::metadata(&path)?.len() as f64 / 1048576.0;
            let mut to_in = false;
            // file txt đi kèm: tên và nội dung theo info_parts
            let (txt_name, info_txt) = info_parts(rw, aid);
            if let Err(ex) = std::fs::write(vdir.join(&txt_name), &info_txt) {
                println!("[VIDEO] Không ghi được {}: {}", txt_name, cut(&ex.to_string(), 100));
            }
            if let Some(fid_folder) = folder_ids.get(game) {
                let dname = tai_ho_dung_hieu_lam::safe_name(&title, aid, None, Some(300), &author);
                let desc = format!("{}\n{}\nhttps://www.douyin.com/video/{}", author, title, aid);
                let mut g = drive_m.lock().unwrap();
                let fid = g.upload_video(fid_folder, &path, &dname, aid, &desc, in_id.is_some(), &post_time(rw))?;
                if let Err(ex) = g.upload_text(fid_folder, &txt_name, &info_txt, aid, &post_time(rw)) {
                    println!("[VIDEO] Upload {} lỗi: {}", txt_name, cut(&ex.to_string(), 120));
                }
                if let Some(inid) = &in_id {
                    // bản thứ hai vào srtpx/in để bóc hardsub
                    match g.copy_to_srtpx(&fid, inid, &dname) {
                        Ok(()) => {
                            to_in = true;
                            counts.lock().unwrap().in_ok += 1;
                        }
                        Err(ex) => {
                            counts.lock().unwrap().in_fail += 1;
                            println!("[VIDEO] Copy sang srtpx/in lỗi {}: {} (lần sau tự copy bù)", aid, cut(&ex.to_string(), 150));
                        }
                    }
                }
            }
            counts.lock().unwrap().ok += 1;
            let shown = if title.is_empty() { aid.to_string() } else { cut(&title, 60) };
            let dest = if !folder_ids.is_empty() {
                format!(" -> Drive/{}{}", GAME_FOLDERS[game], if to_in { " + srtpx/in" } else { "" })
            } else {
                String::new()
            };
            println!("[VIDEO] OK {} ({:.1} MB){}", shown, mb, dest);
            Ok(())
        })();
        if let Err(ex) = r {
            counts.lock().unwrap().fail += 1;
            println!("[VIDEO] LỖI {}: {}", aid, cut(&ex.to_string(), 200));
        }
        let pause = 0.3 + rand::random::<f64>() * 0.5;
        std::thread::sleep(Duration::from_secs_f64(pause));
    };

    std::thread::scope(|s| {
        for _ in 0..nworkers {
            s.spawn(|| loop {
                let i = next.fetch_add(1, Ordering::SeqCst);
                if i >= todo.len() {
                    break;
                }
                job(&todo[i]);
            });
        }
    });
    let c = counts.lock().unwrap();
    println!(
        "[VIDEO] Xong: tải mới {}, lỗi {}, chưa kịp {} (hết {} phút - lần sau tự tải tiếp), đã có từ trước {}, bỏ qua không phải Genshin/HSR/ZZZ {}.",
        c.ok, c.fail, c.late, opts.minutes, skipped, c.skip
    );
    if in_id.is_some() {
        println!("[VIDEO] srtpx/in: copy được {}, lỗi {}.", c.in_ok, c.in_fail);
    }
    // cập nhật txt SAU khi tải xong để không làm chậm việc tải video mới
    let drive = drive_m.into_inner().unwrap();
    update_info_files(drive, &folder_ids, &folder_of, &order, &cands, opts.workers);
}


/// Video đã có trên Drive: cập nhật tên/nội dung file txt (thời gian đăng + số tim), chạy song song.
fn update_info_files(
    drive: &mut Drive,
    folder_ids: &[String],
    folder_of: &HashMap<String, usize>,
    order: &[String],
    cands: &HashMap<String, &Row>,
    workers: usize,
) {
    let t_up = Instant::now();
    for (i, folder) in folder_ids.iter().enumerate() {
        let infos = match drive.info_files(folder) {
            Ok(v) => v,
            Err(ex) => {
                println!("[VIDEO] Không đọc được file txt trên Drive: {}", cut(&ex.to_string(), 120));
                continue;
            }
        };
        let aids: Vec<&String> = order.iter().filter(|a| folder_of.get(*a) == Some(&i)).collect();
        let next = AtomicUsize::new(0);
        let (upd, same, fail) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicUsize::new(0));
        std::thread::scope(|s| {
            for _ in 0..workers.max(1).min(aids.len()) {
                let mut d = drive.clone(); // mỗi luồng một client riêng
                let (infos, aids, next, upd, same, fail) = (&infos, &aids, &next, &upd, &same, &fail);
                s.spawn(move || {
                    while !stopped() && t_up.elapsed().as_secs_f64() <= 180.0 {
                        let Some(&aid) = aids.get(next.fetch_add(1, Ordering::SeqCst)) else { break };
                        let (name, text) = info_parts(cands[aid], aid);
                        let posted = post_time(cands[aid]);
                        let r = match infos.get(aid) {
                            Some((_, old, _)) if *old == name => {
                                same.fetch_add(1, Ordering::Relaxed);
                                continue;
                            }
                            Some((id, _, created)) => {
                                let moc = if posted.is_empty() { created } else { &posted };
                                d.sua_txt_chu_khong_phai_thich(id, &name, &text, moc)
                            }
                            None => d.upload_text(folder, &name, &text, aid, &posted).map(|_| ()),
                        };
                        match r {
                            Ok(()) => {
                                upd.fetch_add(1, Ordering::Relaxed);
                            }
                            Err(ex) => {
                                fail.fetch_add(1, Ordering::Relaxed);
                                println!("[VIDEO] Cập nhật txt lỗi {}: {}", aid, cut(&ex.to_string(), 120));
                            }
                        }
                    }
                });
            }
        });
        println!(
            "[VIDEO] File txt trong {}: cập nhật/tạo {}, không đổi {}, lỗi {}.",
            GAME_FOLDERS[i],
            upd.into_inner(),
            same.into_inner(),
            fail.into_inner()
        );
    }
}
