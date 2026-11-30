//! Đọc danh sách link + xử lý dữ liệu API (thuần, không cần trình duyệt).
use crate::model_chu_ai_them::*;
use crate::do_vo_dung_util::*;
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, NON_ALPHANUMERIC};
use serde_json::Value;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const PRIVATE_HINTS: [&str; 2] = ["私密账号", "账号为私密"];
pub const GONE_HINTS: [&str; 5] = ["账号已注销", "已被封禁", "账号已封禁", "账号不存在", "用户不存在"];

// ============================================================================ 1. ĐỌC DANH SÁCH
lazy_re!(list_prefix, r"^\s*(?:[-*+]|\d+[.)])\s+(?:\[[ xX]\]\s*)?");
lazy_re!(md_link, r"^\[(.*)\]\((https?://[^\s)]+)\)\s*$");
lazy_re!(user_path, r"^/(?:share/)?user/([^/?#]+)");
lazy_re!(search_path, r"^/search/([^/?#]+)");
lazy_re!(http_start, r"^https?://");

/// Giống quote(s, safe="") của Python.
const QUOTE_SET: &AsciiSet = &NON_ALPHANUMERIC.remove(b'-').remove(b'.').remove(b'_').remove(b'~');

/// Phần path của URL (giống urlparse(url).path).
fn url_path(url: &str) -> String {
    let rest = match url.find("://") {
        Some(i) => &url[i + 3..],
        None => url,
    };
    let path = match rest.find('/') {
        Some(i) => &rest[i..],
        None => "",
    };
    let end = path.find(|c| c == '?' || c == '#').unwrap_or(path.len());
    path[..end].to_string()
}

pub fn make_entry(name: &str, url: &str) -> Entry {
    let path = url_path(url);
    let mut keyword = name.to_string();
    let mut sec_uid = String::new();
    if let Some(c) = user_path().captures(&path) {
        sec_uid = c[1].to_string();
    } else if let Some(c) = search_path().captures(&path) {
        keyword = percent_decode_str(&c[1]).decode_utf8_lossy().into_owned();
    }
    if keyword.is_empty() {
        keyword = if !name.is_empty() { name.to_string() } else { sec_uid.clone() };
    }
    Entry {
        name: if name.is_empty() { keyword.clone() } else { name.to_string() },
        keyword,
        url: url.to_string(),
        sec_uid,
    }
}

pub fn parse_input(path: &Path) -> Result<Vec<Entry>, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Không đọc được {}: {}", path.display(), e))?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    let text = text.trim_start_matches('\u{feff}');
    let mut entries = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = list_prefix().replace(line, "").trim().to_string();
        let entry = if let Some(m) = md_link().captures(&line) {
            make_entry(m[1].trim(), &m[2])
        } else if http_start().is_match(&line) {
            make_entry("", &line)
        } else {
            let url = format!("{}/search/{}?type=user", BASE, utf8_percent_encode(&line, QUOTE_SET));
            make_entry(&line, &url)
        };
        let key = if !entry.sec_uid.is_empty() { entry.sec_uid.clone() } else { entry.url.clone() };
        if !seen.insert(key) {
            continue;
        }
        entries.push(entry);
    }
    Ok(entries)
}

/// Tìm file link_unique* (không phân biệt hoa/thường) trong thư mục hiện tại.
fn find_link_unique() -> Option<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(".")
        .ok()?
        .filter_map(|e| e.ok())
        .filter(|e| e.path().is_file())
        .filter(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("link_unique"))
        .map(|e| e.path())
        .collect();
    found.sort();
    found.into_iter().next()
}

pub fn resolve_input(arg: Option<&str>) -> Result<PathBuf, String> {
    if let Some(a) = arg {
        let p = PathBuf::from(a);
        if !p.exists() {
            return Err(format!("Không thấy file: {}", p.display()));
        }
        return Ok(p);
    }
    find_link_unique().ok_or_else(|| {
        "Không thấy file link_unique* trong thư mục hiện tại. Hãy đặt file link_unique.txt \
         cùng thư mục chạy, hoặc chỉ định:  tsundere link_unique.txt"
            .to_string()
    })
}

// ============================================================================ 2. XỬ LÝ DỮ LIỆU API
#[derive(Debug, Clone, Default)]
pub struct UserCand {
    pub sec_uid: String,
    pub nickname: String,
    pub unique_id: String,
    pub short_id: String,
    pub uid: String,
    pub followers: i64,
    pub aweme_count: i64,
}

pub fn best_id(c: &UserCand) -> String {
    let uid = c.unique_id.trim();
    if !uid.is_empty() {
        return uid.to_string();
    }
    let sid = c.short_id.trim();
    if sid.is_empty() || sid == "0" {
        String::new()
    } else {
        sid.to_string()
    }
}

fn add_user(found: &mut Vec<UserCand>, d: &Value) {
    let sec = match d.get("sec_uid").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => s.to_string(),
        _ => return,
    };
    if d.get("nickname").is_none() {
        return;
    }
    let foll_v = d
        .get("follower_count")
        .filter(|v| truthy(v))
        .or_else(|| d.get("mplatform_followers_count"));
    let cand = UserCand {
        sec_uid: sec.clone(),
        nickname: sv(d, "nickname"),
        unique_id: sv(d, "unique_id"),
        short_id: sv(d, "short_id"),
        uid: sv(d, "uid"),
        followers: foll_v.map(as_int).unwrap_or(0),
        aweme_count: d.get("aweme_count").map(as_int).unwrap_or(0),
    };
    match found.iter_mut().find(|u| u.sec_uid == sec) {
        None => found.push(cand),
        Some(old) => {
            if old.nickname.is_empty() && !cand.nickname.is_empty() {
                old.nickname = cand.nickname;
            }
            if old.unique_id.is_empty() && !cand.unique_id.is_empty() {
                old.unique_id = cand.unique_id;
            }
            if old.short_id.is_empty() && !cand.short_id.is_empty() {
                old.short_id = cand.short_id;
            }
            if old.uid.is_empty() && !cand.uid.is_empty() {
                old.uid = cand.uid;
            }
            if old.followers == 0 && cand.followers != 0 {
                old.followers = cand.followers;
            }
            if old.aweme_count == 0 && cand.aweme_count != 0 {
                old.aweme_count = cand.aweme_count;
            }
        }
    }
}

fn walk_users(found: &mut Vec<UserCand>, x: &Value, depth: u32) {
    if depth > 12 {
        return;
    }
    match x {
        Value::Object(m) => {
            if let Some(Value::Array(list)) = m.get("user_list") {
                for it in list {
                    if let Some(ui) = it.get("user_info") {
                        if ui.is_object() {
                            add_user(found, ui);
                        }
                    }
                }
            }
            add_user(found, x);
            for v in m.values() {
                walk_users(found, v, depth + 1);
            }
        }
        Value::Array(a) => {
            for v in a {
                walk_users(found, v, depth + 1);
            }
        }
        _ => {}
    }
}

/// Tìm mọi object "người dùng" (có sec_uid + nickname) trong JSON bất kỳ, giữ thứ tự xuất hiện.
pub fn extract_users(data: &Value) -> Vec<UserCand> {
    let mut found = Vec::new();
    walk_users(&mut found, data, 0);
    found
}

pub fn is_image_post(item: &Value) -> bool {
    if item.get("images").map(truthy).unwrap_or(false) {
        return true;
    }
    matches!(item.get("aweme_type").and_then(Value::as_i64), Some(2) | Some(68))
}

/// like / share / lưu của một bài; -1 = API không trả số liệu đó.
pub fn post_stats(it: &Value) -> (i64, i64, i64) {
    let st = it.get("statistics").filter(|v| v.is_object());
    let g = |key: &str| -> i64 {
        let srcs: [Option<&Value>; 2] = [st, Some(it)];
        for src in srcs.iter().flatten() {
            if let Some(v) = src.get(key) {
                let empty = v.is_null() || v.as_str() == Some("");
                if !empty {
                    return as_int(v).max(0);
                }
            }
        }
        -1
    };
    (g("digg_count"), g("share_count"), g("collect_count"))
}

/// aweme_id của Douyin là snowflake: 32 bit cao = unix timestamp lúc tạo video.
pub fn ts_from_aweme_id(n: i64) -> i64 {
    if n <= 0 {
        return 0;
    }
    let ts = n >> 32;
    if ts >= 1_400_000_000 && (ts as f64) <= now_unix() + 86400.0 {
        ts
    } else {
        0
    }
}

#[derive(Debug, Clone)]
pub struct PostInfo {
    pub ts: i64,
    pub aweme_id: String,
    pub desc: String,
    pub kind: String,
    pub likes: i64,
    pub shares: i64,
    pub saves: i64,
}

/// Từ danh sách bài đăng lấy bài MỚI NHẤT (create_time lớn nhất).
pub fn summarize_posts(aweme_list: &[Value], only_video: bool) -> Option<PostInfo> {
    let mut best: Option<(i64, &Value)> = None;
    for it in aweme_list {
        if !it.is_object() {
            continue;
        }
        let mut ts = it.get("create_time").map(as_int).unwrap_or(0);
        if ts > 1_000_000_000_000 {
            ts /= 1000;
        }
        if ts <= 0 {
            // API di động m.douyin.com KHÔNG có create_time -> suy ra từ aweme_id
            ts = ts_from_aweme_id(it.get("aweme_id").map(as_int).unwrap_or(0));
        }
        if ts <= 0 {
            continue;
        }
        if only_video && is_image_post(it) {
            continue;
        }
        match best {
            Some((bt, _)) if bt >= ts => {}
            _ => best = Some((ts, it)),
        }
    }
    let (ts, it) = best?;
    let (likes, shares, saves) = post_stats(it);
    Some(PostInfo {
        ts,
        aweme_id: sv(it, "aweme_id"),
        desc: take_chars(&collapse_ws(&sv(it, "desc")), 100),
        kind: if is_image_post(it) { "ảnh (图文)".to_string() } else { "video".to_string() },
        likes,
        shares,
        saves,
    })
}

pub fn classify_page(text: &str) -> Option<(&'static str, String)> {
    for h in PRIVATE_HINTS {
        if text.contains(h) {
            return Some((ST_PRIVATE, format!("trang hiển thị: {}", h)));
        }
    }
    for h in GONE_HINTS {
        if text.contains(h) {
            return Some((ST_GONE, format!("trang hiển thị: {}", h)));
        }
    }
    None
}

// ============================================================================ 3. TRANG CÁ NHÂN DI ĐỘNG
lazy_re!(title_suffix, r"\s*(?:的抖音(?:主页|号)?|的个人主页|的主页|[-|｜]\s*抖音.*|\s抖音)\s*$");
lazy_re!(state_re, r"(?:_ROUTER_DATA|__INITIAL_STATE__|RENDER_DATA)\s*=\s*(\{)");
lazy_re!(nick_re, r##""nickname"\s*:\s*"((?:[^"\\]|\\.)*)""##);
lazy_re!(uid_re, r##""unique_id"\s*:\s*"([^"]+)""##);
lazy_re!(sid_re, r##""short_id"\s*:\s*"(\d{3,})""##);
lazy_re!(foll_re, r##""(?:mplatform_followers_count|follower_count)"\s*:\s*(\d+)"##);
lazy_re!(og1_re, r##"(?i)<meta[^>]+property=["']og:title["'][^>]+content=["']([^"']+)"##);
lazy_re!(og2_re, r##"(?i)<meta[^>]+content=["']([^"']+)["'][^>]+property=["']og:title"##);
lazy_re!(title_re, r"(?i)<title[^>]*>([^<]+)</title>");
lazy_re!(douyin_id_re, r"抖音号[:：]\s*([A-Za-z0-9_.\-]+)");

fn clean_title(t: &str) -> String {
    let mut t = collapse_ws(t);
    for _ in 0..2 {
        t = title_suffix().replace(&t, "").trim().to_string();
    }
    let low = t.to_lowercase();
    let bad = ["", "抖音", "douyin", "抖音分享", "抖音-记录美好生活", "抖音-记录美好生活!"];
    if bad.contains(&low.as_str()) {
        String::new()
    } else {
        t
    }
}

fn char_window(s: &str, lo: isize, hi: usize) -> &str {
    let mut lo = lo.max(0) as usize;
    let mut hi = hi.min(s.len());
    while lo < s.len() && !s.is_char_boundary(lo) {
        lo += 1;
    }
    while hi > 0 && !s.is_char_boundary(hi) {
        hi -= 1;
    }
    if lo >= hi {
        ""
    } else {
        &s[lo..hi]
    }
}

#[derive(Debug, Clone, Default)]
pub struct ProfileHint {
    pub nickname: String,
    pub douyin_id: String,
    pub followers: i64,
}

/// Lấy tên tài khoản / Douyin ID / người theo dõi từ HTML trang chia sẻ di động.
pub fn parse_profile_html(html: &str, sec_uid: &str) -> ProfileHint {
    let mut out = ProfileHint::default();
    if html.is_empty() {
        return out;
    }
    // (1) JSON nhúng trong <script>
    for m in state_re().captures_iter(html) {
        let start = m.get(1).unwrap().start();
        let mut de = serde_json::Deserializer::from_str(&html[start..]).into_iter::<Value>();
        let data = match de.next() {
            Some(Ok(v)) => v,
            _ => continue,
        };
        let users = extract_users(&data);
        let pick = users.iter().find(|u| u.sec_uid == sec_uid).or_else(|| users.first());
        if let Some(p) = pick {
            if !p.nickname.is_empty() {
                out.nickname = p.nickname.clone();
                out.douyin_id = best_id(p);
                out.followers = p.followers;
                break;
            }
        }
    }
    // (2) "nickname" nằm gần sec_uid (JSON bị escape hoặc không)
    if out.nickname.is_empty() && !sec_uid.is_empty() {
        for (pos, _) in html.match_indices(sec_uid) {
            let win = char_window(html, pos as isize - 3000, pos + sec_uid.len() + 3000).replace("\\\"", "\"");
            if let Some(nm) = nick_re().captures(&win) {
                let raw = nm[1].to_string();
                out.nickname = serde_json::from_str::<String>(&format!("\"{}\"", raw)).unwrap_or(raw);
                let um = uid_re()
                    .captures(&win)
                    .or_else(|| sid_re().captures(&win))
                    .map(|c| c[1].to_string());
                out.douyin_id = um.unwrap_or_default();
                out.followers = foll_re()
                    .captures(&win)
                    .and_then(|c| c[1].parse::<i64>().ok())
                    .unwrap_or(0);
                break;
            }
        }
    }
    // (3) <title> / og:title
    if out.nickname.is_empty() {
        for re in [og1_re(), og2_re(), title_re()] {
            if let Some(tm) = re.captures(html) {
                let name = clean_title(&tm[1]);
                if !name.is_empty() {
                    out.nickname = name;
                    break;
                }
            }
        }
    }
    // (4) 抖音号 hiển thị trên trang
    if out.douyin_id.is_empty() {
        if let Some(im) = douyin_id_re().captures(html) {
            out.douyin_id = im[1].to_string();
        }
    }
    out
}
