//! Thu các phản hồi API mà trang Douyin tự gọi (không tự gọi API nào).
use crate::baka_noi_mang::{Cdp, CdpError};
use crate::model_chu_ai_them::note_server_date;
use crate::doc_giup_chu_khong_thich::extract_users;
use crate::do_vo_dung_util::{truthy, value_str};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashMap;

#[derive(Debug, Clone)]
pub struct RespInfo {
    pub request_id: String,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub rtype: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Kind {
    Post,
    Detail,
    Profile,
    Any,
    Search,
}

#[derive(Default)]
pub struct Collector {
    pending: Vec<(Kind, String, RespInfo)>,
    pub search: Vec<(String, Value)>,
    pub posts: Vec<(String, Value)>,
    pub profiles: Vec<(String, Value)>,
    pub details: Vec<Value>,
    pub user_search_seen: bool,
    pub verify_required: bool,
}

fn is_user_search_url(url: &str) -> bool {
    url.contains("aweme_user_web") || url.contains("/discover/search/")
}

fn is_so_url(url: &str) -> bool {
    url.contains("so.douyin.com")
}

fn maybe_json(r: &RespInfo) -> bool {
    r.headers.get("content-type").map_or(true, |ct| {
        let ct = ct.to_lowercase();
        ct.is_empty() || ["json", "javascript", "text/plain"].iter().any(|k| ct.contains(k))
    })
}

/// Phản hồi lỗi "cần xác minh" (captcha) nằm trong 4000 ký tự đầu của JSON.
fn needs_verify(data: &Value) -> bool {
    data.to_string().chars().take(4000).collect::<String>().contains("verify_check")
}

/// Phân loại một phản hồi mạng; `None` = bỏ qua.
fn classify(resp: &RespInfo) -> Option<Kind> {
    let url = resp.url.as_str();
    let is_xhr = resp.rtype == "xhr" || resp.rtype == "fetch";

    if is_so_url(url) {
        return is_xhr.then_some(Kind::Search);
    }
    if url.contains("m.douyin.com/web/api/v2/aweme/post/") {
        return Some(Kind::Post);
    }
    if !url.contains("douyin.com/aweme/") {
        let candidate = url.contains("douyin.com") && is_xhr && maybe_json(resp);
        return candidate.then_some(Kind::Any);
    }
    if !url.contains("douyin.com/aweme/v1/web/") {
        return maybe_json(resp).then_some(Kind::Any);
    }
    if url.contains("/aweme/v1/web/aweme/detail/") {
        Some(Kind::Detail)
    } else if url.contains("/aweme/v1/web/aweme/post/") {
        Some(Kind::Post)
    } else if url.contains("/aweme/v1/web/user/profile/other/") {
        Some(Kind::Profile)
    } else if url.contains("search") {
        Some(Kind::Search)
    } else {
        None
    }
}

/// Mục bài đăng có `create_time` hoặc `aweme_id`.
fn looks_like_post(x: &Value) -> bool {
    x.is_object()
        && (x.get("create_time").map_or(false, truthy) || x.get("aweme_id").map_or(false, truthy))
}

/// Mục chi tiết video có `aweme_id` và `statistics`.
fn looks_like_detail(x: &Value) -> bool {
    x.is_object()
        && x.get("aweme_id").map_or(false, truthy)
        && x.get("statistics").map_or(false, Value::is_object)
}

/// Lấy body phản hồi qua CDP (thử lại 3 lần).
fn fetch_body(cdp: &mut Cdp, rid: &str) -> Result<String, CdpError> {
    let mut last: Option<CdpError> = None;
    for _ in 0..3 {
        match cdp.call_with("Network.getResponseBody", json!({"requestId": rid}), true, 5.0) {
            Ok(r) => {
                let b = r.get("body").and_then(Value::as_str).unwrap_or("");
                if r.get("base64Encoded").and_then(Value::as_bool) == Some(true) {
                    let bytes = base64::engine::general_purpose::STANDARD
                        .decode(b)
                        .map_err(|e| CdpError::Failed(e.to_string()))?;
                    return Ok(String::from_utf8_lossy(&bytes).into_owned());
                }
                return Ok(b.to_string());
            }
            Err(CdpError::Closed(m)) => return Err(CdpError::Closed(m)),
            Err(e) => {
                last = Some(e);
                cdp.pump(0.05)?;
            }
        }
    }
    Err(last.unwrap_or_else(|| CdpError::Failed("không đọc được body".to_string())))
}

impl Collector {
    pub fn new() -> Collector {
        Collector::default()
    }

    pub fn reset(&mut self) {
        *self = Collector::default();
    }

    /// Nhận các sự kiện CDP; chỉ giữ Network.responseReceived.
    pub fn ingest<I: IntoIterator<Item = (String, Value)>>(&mut self, events: I) {
        for (method, p) in events {
            if method != "Network.responseReceived" {
                continue;
            }
            let r = p.get("response").cloned().unwrap_or_else(|| json!({}));
            let mut headers = HashMap::new();
            if let Some(h) = r.get("headers").and_then(Value::as_object) {
                for (k, v) in h {
                    headers.insert(k.to_lowercase(), value_str(v));
                }
            }
            let info = RespInfo {
                request_id: p.get("requestId").and_then(Value::as_str).unwrap_or("").to_string(),
                url: r.get("url").and_then(Value::as_str).unwrap_or("").to_string(),
                headers,
                rtype: p.get("type").and_then(Value::as_str).unwrap_or("").to_lowercase(),
            };
            self.on_response(info);
        }
    }

    fn on_response(&mut self, resp: RespInfo) {
        if resp.url.contains("douyin.com") {
            note_server_date(resp.headers.get("date").map(String::as_str));
        }
        if let Some(kind) = classify(&resp) {
            let url = resp.url.clone();
            self.pending.push((kind, url, resp));
        }
    }

    /// Đọc nội dung các phản hồi đã bắt được. Lỗi từng phản hồi bị bỏ qua.
    pub fn drain(&mut self, cdp: &mut Cdp) {
        for (kind, url, resp) in std::mem::take(&mut self.pending) {
            let Ok(body) = fetch_body(cdp, &resp.request_id) else { continue };
            let Ok(data) = serde_json::from_str::<Value>(&body) else { continue };
            self.absorb(kind, url, data);
        }
    }

    /// Phân loại nội dung JSON của một phản hồi vào đúng kho.
    fn absorb(&mut self, kind: Kind, url: String, data: Value) {
        if let Some(det) = data.get("aweme_detail").filter(|d| d.is_object()) {
            self.details.push(det.clone());
            return;
        }
        if let Some(list) = data.get("item_list").and_then(Value::as_array) {
            self.details.extend(list.iter().filter(|it| looks_like_detail(it)).cloned());
        }
        if kind == Kind::Detail {
            return;
        }
        if kind != Kind::Post {
            let has_posts = data
                .get("aweme_list")
                .and_then(Value::as_array)
                .map_or(false, |list| list.iter().any(looks_like_post));
            if has_posts {
                self.posts.push((url, data));
                return;
            }
        }
        match kind {
            Kind::Any => {
                if !extract_users(&data).is_empty() {
                    self.profiles.push((url, data));
                }
            }
            Kind::Post => self.posts.push((url, data)),
            Kind::Profile => self.profiles.push((url, data)),
            _ => self.absorb_search(url, data),
        }
    }

    fn absorb_search(&mut self, url: String, data: Value) {
        if is_so_url(&url) {
            if extract_users(&data).is_empty() && needs_verify(&data) {
                self.verify_required = true;
            }
            self.search.push((url, data));
            return;
        }
        let is_user = is_user_search_url(&url);
        let no_users = extract_users(&data).is_empty();
        let verify = needs_verify(&data);
        self.search.push((url, data));
        if is_user {
            self.user_search_seen = true;
            if no_users && verify {
                self.verify_required = true;
            }
        }
    }
}
