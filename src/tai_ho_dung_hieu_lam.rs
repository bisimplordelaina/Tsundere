//! Tải video Douyin chỉ bằng TRANG CHIA SẺ DI ĐỘNG - không cần yt-dlp, không cần cookie.
//!   1) xin cookie ttwid ẩn danh từ bytedance
//!   2) mở https://www.iesdouyin.com/share/video/<ID>/ lấy link phát
//!   3) tải file mp4
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const UA_MOBILE: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 \
(KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";
const SHORT_HOSTS: [&str; 3] = ["v.douyin.com", "vm.douyin.com", "iesdouyin.com"];

lazy_re!(id_full_re, r"^\d{15,20}$");
lazy_re!(url_re, r##"https?://[^\s\u{3000}"'<>，。！）】》]+"##);
lazy_re!(direct1_re, r"douyin\.com/(?:video|note|slides)/(\d{15,20})");
lazy_re!(direct2_re, r"iesdouyin\.com/share/(?:video|note|slides)/(\d{15,20})");
lazy_re!(direct3_re, r"[?&](?:modal_id|aweme_id|item_id|vid)=(\d{15,20})");
lazy_re!(router_re, r"(?s)window\._ROUTER_DATA\s*=\s*(\{.*?\})\s*</script>");
lazy_re!(ttwid_re, r"^ttwid=([^;]+)");
lazy_re!(bad_chars_re, r#"[\\/:*?"<>|\r\n\t]+"#);
lazy_re!(spaces_re, r"\s+");
lazy_re!(scheme_re, r"^https?://");

// ------------------------------------------------------------------ log (tee ra log.txt nếu được bật)
static LOG: Mutex<Option<File>> = Mutex::new(None);

pub fn set_log(f: File) {
    *LOG.lock().unwrap() = Some(f);
}

/// In ra màn hình và (nếu bật) ghi thêm vào log.txt.
pub fn say(s: &str) {
    println!("{}", s);
    if let Ok(mut g) = LOG.lock() {
        if let Some(f) = g.as_mut() {
            let _ = writeln!(f, "{}", s);
            let _ = f.flush();
        }
    }
}

fn agent(timeout: f64) -> ureq::Agent {
    let d = Duration::from_secs_f64(timeout);
    ureq::AgentBuilder::new()
        .timeout_connect(d)
        .timeout_read(d)
        .timeout_write(d)
        .build()
}

// ------------------------------------------------------------------ đổi link -> ID video
pub fn extract_url(text: &str) -> Option<String> {
    url_re()
        .find(text)
        .map(|m| m.as_str().trim_end_matches(|c| ".,;)".contains(c)).to_string())
}

pub fn video_id_from_url(url: &str) -> Option<String> {
    for rx in [direct1_re(), direct2_re(), direct3_re()] {
        if let Some(m) = rx.captures(url) {
            return Some(m[1].to_string());
        }
    }
    None
}

/// Theo chuyển hướng link rút gọn để lấy ID thật. Lỗi mạng -> None.
pub fn resolve_short(url: &str, timeout: f64) -> Option<String> {
    let resp = agent(timeout).get(url).set("User-Agent", UA_MOBILE).call().ok()?;
    video_id_from_url(resp.get_url())
}

/// Dòng người dùng dán vào -> Ok(ID video) hoặc Err(lý do lỗi).
pub fn to_video_id(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("dong trong".to_string());
    }
    let url = match extract_url(text) {
        None => {
            if id_full_re().is_match(text) {
                return Ok(text.to_string());
            }
            return Err("khong thay link/ID Douyin".to_string());
        }
        Some(u) => u,
    };
    if let Some(v) = video_id_from_url(&url) {
        return Ok(v);
    }
    let host = scheme_re().replace(&url, "").split('/').next().unwrap_or("").to_lowercase();
    if SHORT_HOSTS.iter().any(|h| host.ends_with(h)) {
        return match resolve_short(&url, 15.0) {
            Some(v) => Ok(v),
            None => Err("khong mo duoc link rut gon (kiem tra mang), thu dan link day du douyin.com/video/...".to_string()),
        };
    }
    if host.contains("douyin.com") {
        return Err("link nay la trang tim kiem/danh sach, khong chua video. Mo 1 video roi copy link cua video do \
(dang douyin.com/video/... hoac co modal_id=...)"
            .to_string());
    }
    Err(format!("khong phai link Douyin: {}", url))
}

// ------------------------------------------------------------------ lấy thông tin video qua trang chia sẻ
/// Xin cookie ttwid ẩn danh. None nếu thất bại.
pub fn get_ttwid(timeout: f64, tries: u32) -> Option<String> {
    let body = json!({"region": "cn", "aid": 1768, "needFid": false, "service": "www.ixigua.com",
                      "migrate_info": {"ticket": "", "source": "node"}, "cbUrlProtocol": "https", "union": true});
    let ag = agent(timeout);
    for i in 0..tries {
        let res = ag
            .post("https://ttwid.bytedance.com/ttwid/union/register/")
            .set("User-Agent", UA_MOBILE)
            .send_json(body.clone());
        match res {
            Ok(r) => {
                for h in r.all("set-cookie") {
                    if let Some(m) = ttwid_re().captures(h) {
                        return Some(m[1].to_string());
                    }
                }
            }
            Err(e) => {
                let s = e.to_string();
                say(&format!("   [ttwid] lan {} loi: {}", i + 1, s.chars().take(150).collect::<String>()));
            }
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
    None
}

fn find_key<'a>(obj: &'a Value, key: &str) -> Option<&'a Value> {
    match obj {
        Value::Object(m) => {
            if let Some(v) = m.get(key) {
                return Some(v);
            }
            for v in m.values() {
                if let Some(r) = find_key(v, key) {
                    if !r.is_null() {
                        return Some(r);
                    }
                }
            }
            None
        }
        Value::Array(a) => {
            for v in a {
                if let Some(r) = find_key(v, key) {
                    if !r.is_null() {
                        return Some(r);
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// HTML trang chia sẻ -> (danh sách link phát, tiêu đề). Err nếu không thấy.
pub fn parse_share_page(html: &str) -> Result<(Vec<String>, String), String> {
    let m = router_re()
        .captures(html)
        .ok_or_else(|| "trang chia se khong co du lieu video (_ROUTER_DATA)".to_string())?;
    let data: Value = serde_json::from_str(&m[1]).map_err(|e| e.to_string())?;
    let urls: Vec<String> = find_key(&data, "play_addr")
        .and_then(|p| p.get("url_list"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|u| u.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    if urls.is_empty() {
        return Err("khong thay link phat video (video rieng tu / da xoa / bai anh / bi gioi han?)".to_string());
    }
    let title = match find_key(&data, "desc") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    };
    let mut cands: Vec<String> = Vec::new();
    for u in &urls {
        // ưu tiên bản /play/ (không gắn logo nếu nguồn cho phép), rồi đến link gốc
        for x in [u.replace("/playwm/", "/play/"), u.clone()] {
            if !cands.contains(&x) {
                cands.push(x);
            }
        }
    }
    Ok((cands, title))
}

/// Mở trang chia sẻ, thử video -> note -> slides. Trả về (các link phát, tiêu đề).
pub fn fetch_info(vid: &str, ttwid: Option<&str>) -> Result<(Vec<String>, String)> {
    let ag = agent(30.0);
    let mut last: Option<String> = None;
    for kind in ["video", "note", "slides"] {
        let url = format!("https://www.iesdouyin.com/share/{}/{}/", kind, vid);
        for _attempt in 0..2 {
            let mut req = ag.get(&url).set("User-Agent", UA_MOBILE);
            if let Some(t) = ttwid {
                req = req.set("Cookie", &format!("ttwid={}", t));
            }
            match req.call() {
                Ok(resp) => {
                    let mut buf: Vec<u8> = Vec::new();
                    if let Err(e) = resp.into_reader().take(50_000_000).read_to_end(&mut buf) {
                        last = Some(e.to_string());
                        std::thread::sleep(Duration::from_millis(1500));
                        continue;
                    }
                    let html = String::from_utf8_lossy(&buf).into_owned();
                    match parse_share_page(&html) {
                        Ok(r) => return Ok(r),
                        Err(e) => {
                            last = Some(e); // trang mở được nhưng không có video -> thử loại khác
                            break;
                        }
                    }
                }
                Err(e) => {
                    last = Some(e.to_string()); // lỗi mạng -> thử lại 1 lần
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        }
    }
    Err(anyhow!(last.unwrap_or_else(|| "khong lay duoc thong tin video".to_string())))
}

// ------------------------------------------------------------------ tải file
/// Tên file "<tác giả> - <tiêu đề đầy đủ> [ID].mp4" (không có tác giả thì "<tiêu đề> [ID].mp4").
/// max_bytes: giới hạn độ dài tên theo byte UTF-8 (None = không cắt, dùng cho tên trên Drive).
/// Khi cần cắt thì chỉ cắt phần tiêu đề, tên tác giả luôn giữ ở đầu.
pub fn safe_name(title: &str, vid: &str, max_bytes: Option<usize>, max_chars: Option<usize>, author: &str) -> String {
    let t = bad_chars_re().replace_all(title, " ");
    let t = spaces_re().replace_all(&t, " ");
    let mut name = t.trim_matches(|c| c == ' ' || c == '.').to_string();
    if name.is_empty() {
        name = "douyin".to_string();
    }
    let a = bad_chars_re().replace_all(author, " ");
    let a = spaces_re().replace_all(&a, " ");
    let au: String = a.trim_matches(|c| c == ' ' || c == '.').chars().take(60).collect();
    let prefix = if au.is_empty() { String::new() } else { format!("{} - ", au) };
    if let Some(mc) = max_chars {
        name = name.chars().take(mc).collect();
    }
    if let Some(mb) = max_bytes {
        let budget = mb as i64 - prefix.len() as i64;
        while !name.is_empty() && name.len() as i64 > budget {
            name.pop();
        }
    }
    format!("{}{} [{}].mp4", prefix, name.trim_matches(|c| c == ' ' || c == '.'), vid)
}

fn download_one(url: &str, path: &Path, tmp: &Path, timeout: f64) -> Result<()> {
    let resp = match agent(timeout)
        .get(url)
        .set("User-Agent", UA_MOBILE)
        .set("Referer", "https://www.douyin.com/")
        .call()
    {
        Ok(r) => r,
        Err(e) => return Err(anyhow!("{}", e)),
    };
    let ctype = resp.header("Content-Type").unwrap_or("").to_lowercase();
    if ctype.contains("text/html") || ctype.contains("json") {
        return Err(anyhow!("server tra ve {} thay vi video", ctype));
    }
    let total: u64 = resp.header("Content-Length").and_then(|v| v.parse().ok()).unwrap_or(0);
    let mut reader = resp.into_reader();
    let mut f = File::create(tmp)?;
    let mut buf = vec![0u8; 1 << 16];
    let mut got: u64 = 0;
    let mut last_print = Instant::now().checked_sub(Duration::from_secs(5)).unwrap_or_else(Instant::now);
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        f.write_all(&buf[..n])?;
        got += n as u64;
        if last_print.elapsed().as_secs_f64() > 1.0 {
            last_print = Instant::now();
            let tot = if total > 0 { format!(" / {:.1} MB", total as f64 / 1048576.0) } else { String::new() };
            say(&format!("   ... {:.1} MB{}", got as f64 / 1048576.0, tot));
        }
    }
    f.flush()?;
    drop(f);
    let size = std::fs::metadata(tmp)?.len();
    if size < 10000 {
        return Err(anyhow!("file tai ve qua nho ({} byte), khong phai video", size));
    }
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Thử lần lượt các link phát cho tới khi được 1 file. Err nếu tất cả đều lỗi.
pub fn download_file(cands: &[String], path: &Path, timeout: f64) -> Result<()> {
    let mut last: Option<anyhow::Error> = None;
    for u in cands {
        let mut tmp_os = path.as_os_str().to_owned();
        tmp_os.push(".part");
        let tmp = PathBuf::from(tmp_os);
        match download_one(u, path, &tmp, timeout) {
            Ok(()) => return Ok(()),
            Err(e) => {
                let s = e.to_string();
                say(&format!("   [link phat loi] {}", s.chars().take(200).collect::<String>()));
                last = Some(e);
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    Err(last.unwrap_or_else(|| anyhow!("khong tai duoc")))
}
