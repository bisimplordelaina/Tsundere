use crate::do_vo_dung_util::{first_non_empty, now_unix};
use chrono::{Local, TimeZone};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

pub const BASE: &str = "https://www.douyin.com";
pub const MOBILE_QS: &str = "?scene_from=douyin_h5_search&search_entrance=overseas&traffic_source=ZY1112\
&original_source=40&in_tfs=OS&in_ogs=40&browser_type=unknown";

pub const ST_OK: &str = "OK";
pub const ST_NO_VIDEO: &str = "Chưa có video";
pub const ST_PRIVATE: &str = "Riêng tư";
pub const ST_GONE: &str = "Không truy cập được";
pub const ST_ERROR: &str = "Lỗi";

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub keyword: String,
    pub url: String,
    pub sec_uid: String,
}

#[derive(Debug, Clone, Default)]
pub struct Row {
    pub key: String,
    pub keyword: String,
    pub name: String,
    pub status: String,
    pub note: String,
    pub nickname: String,
    pub douyin_id: String,
    pub author: String,
    pub match_label: String,
    pub confident: bool,
    pub sec_uid: String,
    pub followers: i64,
    pub latest_ts: i64,
    pub kind: String,
    pub aweme_id: String,
    pub desc: String,
    pub checked_at: String,
    pub likes: i64,
    pub shares: i64,
    pub saves: i64,
    pub seq: usize,
    pub total: usize,
    pub took: f64,
}

impl Row {
    pub fn new(key: &str, keyword: &str, name: &str) -> Row {
        Row {
            key: key.to_owned(),
            keyword: keyword.to_owned(),
            name: name.to_owned(),
            checked_at: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            likes: -1,
            shares: -1,
            saves: -1,
            ..Row::default()
        }
    }
}

// --- Đồng hồ: lấy giờ chuẩn từ header "Date" của máy chủ Douyin ------------------------------
static SKEW_SAMPLES: Mutex<Vec<f64>> = Mutex::new(Vec::new());
const MAX_SKEW_SAMPLES: usize = 30;
const MIN_SKEW_SAMPLES: usize = 3;
const SKEW_THRESHOLD_SECS: f64 = 120.0;

pub fn note_server_date(date_header: Option<&str>) {
    let Some(h) = date_header else { return };
    let Ok(t) = httpdate::parse_http_date(h) else { return };
    let Ok(d) = t.duration_since(UNIX_EPOCH) else { return };
    let mut v = SKEW_SAMPLES.lock().unwrap();
    v.push(d.as_secs_f64() - now_unix());
    if v.len() > MAX_SKEW_SAMPLES {
        let excess = v.len() - MAX_SKEW_SAMPLES;
        v.drain(..excess);
    }
}

fn median(mut s: Vec<f64>) -> f64 {
    s.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let n = s.len();
    if n % 2 == 1 {
        s[n / 2]
    } else {
        (s[n / 2 - 1] + s[n / 2]) / 2.0
    }
}

/// Giây cần cộng vào giờ máy để ra giờ thật (0 nếu lệch < 2 phút hoặc chưa đủ dữ liệu).
pub fn clock_skew() -> f64 {
    let samples = SKEW_SAMPLES.lock().unwrap().clone();
    if samples.len() < MIN_SKEW_SAMPLES {
        return 0.0;
    }
    let m = median(samples);
    if m.abs() > SKEW_THRESHOLD_SECS {
        m
    } else {
        0.0
    }
}

pub fn now_epoch() -> f64 {
    now_unix() + clock_skew()
}

// --- Định dạng -------------------------------------------------------------------------------
pub fn fmt_dt(ts: i64) -> String {
    Local
        .timestamp_opt(ts, 0)
        .single()
        .map(|d| d.format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_default()
}

pub fn fmt_ago(seconds: f64) -> String {
    let secs = seconds as i64;
    if secs < -300 {
        return format!("giờ đăng ở tương lai (lệch {} phút - kiểm tra)", (-secs).div_euclid(60));
    }
    let secs = secs.max(0);
    let days = secs / 86400;
    match secs {
        0..=59 => "vừa xong".to_string(),
        60..=3599 => format!("{} phút trước", secs / 60),
        3600..=86399 => format!("{} giờ trước", secs / 3600),
        _ if days < 60 => format!("{} ngày trước", days),
        _ if days < 365 => format!("{} ngày trước (~{} tháng)", days, days / 30),
        _ => format!("{} ngày trước (~{:.1} năm)", days, days as f64 / 365.0),
    }
}

/// Dòng kết quả: `[6/71] 2026-10-23 21:09 | 1 ngày trước | Tên | tác giả  [3.4s]`.
/// Trả về (trước_tên, tên, sau_tên). Chế độ "chỉ giờ đăng + tên tác giả" (luôn dùng ở bản Lightpanda).
pub fn result_parts(r: &Row, now_ts: f64) -> (String, String, String) {
    let head = match (r.seq > 0, r.total > 0) {
        (true, true) => format!("[{}/{}] ", r.seq, r.total),
        _ => String::new(),
    };
    let tail = if r.took > 0.0 { format!("  [{:.1}s]", r.took) } else { String::new() };
    let nick = first_non_empty(&[r.nickname.as_str(), r.name.as_str(), r.keyword.as_str()])
        .trim()
        .to_string();

    if r.status == ST_OK {
        let author = r.author.trim();
        let extra = if !author.is_empty() && author != nick {
            format!(" | {}", author)
        } else {
            String::new()
        };
        let before = format!("{}{} | {} | ", head, fmt_dt(r.latest_ts), fmt_ago(now_ts - r.latest_ts as f64));
        return (before, nick, format!("{}{}", extra, tail));
    }

    let note = if r.note.is_empty() { String::new() } else { format!(" - {}", r.note) };
    (head, nick, format!(" | {}{}{}", r.status, note, tail))
}

pub fn format_result(r: &Row, now_ts: f64) -> String {
    let (before, name, after) = result_parts(r, now_ts);
    format!("{}{}{}", before, name, after)
}
