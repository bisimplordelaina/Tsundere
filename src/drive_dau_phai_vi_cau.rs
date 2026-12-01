//! Google Drive qua REST (không cần thư viện Google). Lỗi Drive KHÔNG làm dừng việc quét.
//! Đăng nhập: đọc token.json (định dạng authorized_user của Google: token, refresh_token, client_id,
//! client_secret, token_uri). Bản Rust KHÔNG mở trình duyệt xin quyền lần đầu - hãy tạo token.json trước.
use anyhow::{anyhow, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

const FILES_URL: &str = "https://www.googleapis.com/drive/v3/files";
const UPLOAD_URL: &str = "https://www.googleapis.com/upload/drive/v3/files";
const FOLDER_MIME: &str = "application/vnd.google-apps.folder";

pub struct Known {
    pub id: String,
    pub name: String,
    pub srtpx: String,
}

pub struct Drive {
    folder_name: String,
    token_path: PathBuf,
    creds_path: PathBuf,
    token_json: Value,
    access: String,
    pub folder_id: String,
    file_ids: HashMap<String, String>,
    pub ok: bool,
    agent: ureq::Agent,
}

fn bearer(tok: &str) -> String {
    format!("Bearer {}", tok)
}

fn esc_q(s: &str) -> String {
    s.replace('\'', "\\'")
}

impl Drive {
    pub fn new(folder_name: &str, creds_path: &str) -> Drive {
        let agent = ureq::AgentBuilder::new()
            .timeout_connect(Duration::from_secs(20))
            .timeout_read(Duration::from_secs(120))
            .timeout_write(Duration::from_secs(300))
            .build();
        Drive {
            folder_name: folder_name.to_string(),
            token_path: PathBuf::from("token.json"),
            creds_path: PathBuf::from(creds_path),
            token_json: Value::Null,
            access: String::new(),
            folder_id: String::new(),
            file_ids: HashMap::new(),
            ok: false,
            agent,
        }
    }

    pub fn connect(&mut self) -> bool {
        match self.try_connect() {
            Ok(()) => {
                self.ok = true;
                println!("[Drive] Đã kết nối. Thư mục Drive: {}", self.folder_name);
                true
            }
            Err(ex) => {
                println!("[Drive] Không kết nối được: {}", ex);
                false
            }
        }
    }

    fn try_connect(&mut self) -> Result<()> {
        if !self.token_path.exists() {
            return Err(anyhow!(
                "không thấy {} (bản Rust không tự mở trình duyệt xin quyền; hãy tạo token.json từ {} trước)",
                self.token_path.display(),
                self.creds_path.display()
            ));
        }
        let raw = std::fs::read_to_string(&self.token_path)?;
        self.token_json = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
        if self.token_json["refresh_token"].as_str().map(|s| !s.is_empty()).unwrap_or(false) {
            self.refresh()?;
        } else {
            self.access = self.token_json["token"].as_str().unwrap_or("").to_string();
            if self.access.is_empty() {
                return Err(anyhow!("token.json không có refresh_token lẫn token"));
            }
        }
        self.folder_id = self.get_or_create_folder(&self.folder_name.clone())?;
        Ok(())
    }

    fn refresh(&mut self) -> Result<()> {
        let rt = self.token_json["refresh_token"]
            .as_str()
            .ok_or_else(|| anyhow!("token.json không có refresh_token"))?
            .to_string();
        let cid = self.token_json["client_id"].as_str().unwrap_or("").to_string();
        let cs = self.token_json["client_secret"].as_str().unwrap_or("").to_string();
        let uri = self.token_json["token_uri"]
            .as_str()
            .unwrap_or("https://oauth2.googleapis.com/token")
            .to_string();
        let resp = match self.agent.post(&uri).send_form(&[
            ("client_id", cid.as_str()),
            ("client_secret", cs.as_str()),
            ("refresh_token", rt.as_str()),
            ("grant_type", "refresh_token"),
        ]) {
            Ok(r) => r,
            Err(ureq::Error::Status(code, r)) => {
                let body = r.into_string().unwrap_or_default();
                return Err(anyhow!("làm mới token lỗi HTTP {}: {}", code, body.chars().take(200).collect::<String>()));
            }
            Err(e) => return Err(anyhow!("làm mới token lỗi: {}", e)),
        };
        let v: Value = resp.into_json()?;
        let tok = v["access_token"]
            .as_str()
            .ok_or_else(|| anyhow!("không nhận được access_token"))?
            .to_string();
        self.access = tok.clone();
        self.token_json["token"] = json!(tok);
        let _ = std::fs::write(&self.token_path, serde_json::to_string(&self.token_json)?);
        Ok(())
    }

    /// Gọi API có kèm token; gặp 401 thì làm mới token và thử lại 1 lần.
    fn send<F>(&mut self, f: F) -> Result<Value>
    where
        F: Fn(&ureq::Agent, &str) -> std::result::Result<ureq::Response, ureq::Error>,
    {
        for attempt in 0..2 {
            let res = f(&self.agent, &self.access);
            match res {
                Ok(resp) => return Ok(resp.into_json::<Value>().unwrap_or(Value::Null)),
                Err(ureq::Error::Status(401, _)) if attempt == 0 => {
                    self.refresh()?;
                }
                Err(ureq::Error::Status(code, resp)) => {
                    let body = resp.into_string().unwrap_or_default();
                    return Err(anyhow!("HTTP {}: {}", code, body.chars().take(300).collect::<String>()));
                }
                Err(e) => return Err(anyhow!("{}", e)),
            }
        }
        Err(anyhow!("không gọi được Drive"))
    }

    // ------------------------------------------------------------------ API gốc
    pub fn list(&mut self, q: &str, fields: &str, page_size: u32, page_token: Option<&str>) -> Result<Value> {
        let q = q.to_string();
        let fields = fields.to_string();
        let ps = page_size.to_string();
        let pt = page_token.map(|s| s.to_string());
        self.send(move |agent, tok| {
            let mut req = agent
                .get(FILES_URL)
                .set("Authorization", &bearer(tok))
                .query("q", &q)
                .query("fields", &fields)
                .query("pageSize", &ps);
            if let Some(t) = &pt {
                req = req.query("pageToken", t);
            }
            req.call()
        })
    }

    fn create_json(&mut self, body: &Value, fields: &str) -> Result<Value> {
        let body = body.clone();
        let fields = fields.to_string();
        self.send(move |agent, tok| {
            agent
                .post(FILES_URL)
                .set("Authorization", &bearer(tok))
                .query("fields", &fields)
                .send_json(body.clone())
        })
    }

    fn create_multipart(&mut self, meta: &Value, data: &[u8], mime: &str, fields: &str) -> Result<Value> {
        let boundary = "tsundere_check_boundary_7f3a9c";
        let mut body: Vec<u8> = Vec::with_capacity(data.len() + 1024);
        body.extend_from_slice(
            format!("--{}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n", boundary, meta).as_bytes(),
        );
        body.extend_from_slice(format!("--{}\r\nContent-Type: {}\r\n\r\n", boundary, mime).as_bytes());
        body.extend_from_slice(data);
        body.extend_from_slice(format!("\r\n--{}--", boundary).as_bytes());
        let ctype = format!("multipart/related; boundary={}", boundary);
        let fields = fields.to_string();
        self.send(move |agent, tok| {
            agent
                .post(UPLOAD_URL)
                .set("Authorization", &bearer(tok))
                .set("Content-Type", &ctype)
                .query("uploadType", "multipart")
                .query("fields", &fields)
                .send_bytes(&body)
        })
    }

    fn update_media(&mut self, id: &str, data: &[u8], mime: &str) -> Result<Value> {
        let url = format!("{}/{}", UPLOAD_URL, id);
        let mime = mime.to_string();
        let data = data.to_vec();
        self.send(move |agent, tok| {
            agent
                .request("PATCH", &url)
                .set("Authorization", &bearer(tok))
                .set("Content-Type", &mime)
                .query("uploadType", "media")
                .send_bytes(&data)
        })
    }

    fn update_meta(&mut self, id: &str, body: &Value) -> Result<Value> {
        let url = format!("{}/{}", FILES_URL, id);
        let body = body.clone();
        self.send(move |agent, tok| {
            agent
                .request("PATCH", &url)
                .set("Authorization", &bearer(tok))
                .send_json(body.clone())
        })
    }

    fn copy_file(&mut self, id: &str, body: &Value, fields: &str) -> Result<Value> {
        let url = format!("{}/{}/copy", FILES_URL, id);
        let body = body.clone();
        let fields = fields.to_string();
        self.send(move |agent, tok| {
            agent
                .post(&url)
                .set("Authorization", &bearer(tok))
                .query("fields", &fields)
                .send_json(body.clone())
        })
    }

    // ------------------------------------------------------------------ thư mục kết quả
    fn get_or_create_folder(&mut self, name: &str) -> Result<String> {
        let q = format!("name='{}' and mimeType='{}' and trashed=false", esc_q(name), FOLDER_MIME);
        let res = self.list(&q, "files(id)", 1, None)?;
        if let Some(id) = res["files"][0]["id"].as_str() {
            return Ok(id.to_string());
        }
        let v = self.create_json(&json!({"name": name, "mimeType": FOLDER_MIME}), "id")?;
        v["id"].as_str().map(|s| s.to_string()).ok_or_else(|| anyhow!("tạo thư mục không trả id"))
    }

    /// True nếu file đã lên Drive; False nếu lỗi / không có file / chưa kết nối.
    pub fn upload(&mut self, path: &Path) -> bool {
        if !self.ok || !path.exists() {
            return false;
        }
        let result: Result<()> = (|| {
            let data = std::fs::read(path)?;
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let mime = if path.extension().map(|e| e.to_string_lossy().to_lowercase()) == Some("html".to_string()) {
                "text/html"
            } else {
                "text/plain"
            };
            if let Some(fid) = self.file_ids.get(&name).cloned() {
                self.update_media(&fid, &data, mime)?;
            } else {
                let meta = json!({"name": name, "parents": [self.folder_id]});
                let v = self.create_multipart(&meta, &data, mime, "id")?;
                let id = v["id"].as_str().ok_or_else(|| anyhow!("upload không trả id"))?.to_string();
                self.file_ids.insert(name, id);
            }
            Ok(())
        })();
        match result {
            Ok(()) => true,
            Err(ex) => {
                println!("   [Drive] Upload lỗi (bỏ qua, vẫn chạy tiếp): {}", ex);
                false
            }
        }
    }

    /// Chuyển vào THÙNG RÁC các file kết quả cũ (tên bắt đầu bằng prefix), trừ file của lần chạy này.
    pub fn cleanup_old(&mut self, prefix: &str) -> usize {
        if !self.ok {
            return 0;
        }
        let keep: Vec<String> = self.file_ids.values().cloned().collect();
        let mut trashed = 0usize;
        let result: Result<()> = (|| {
            let mut page: Option<String> = None;
            loop {
                let q = format!("'{}' in parents and trashed=false", self.folder_id);
                let res = self.list(&q, "nextPageToken, files(id,name)", 200, page.as_deref())?;
                if let Some(files) = res["files"].as_array() {
                    for f in files {
                        let id = f["id"].as_str().unwrap_or("");
                        let name = f["name"].as_str().unwrap_or("");
                        if id.is_empty() || keep.iter().any(|k| k == id) || !name.starts_with(prefix) {
                            continue;
                        }
                        self.update_meta(id, &json!({"trashed": true}))?;
                        trashed += 1;
                    }
                }
                page = res["nextPageToken"].as_str().map(|s| s.to_string());
                if page.is_none() {
                    break;
                }
            }
            Ok(())
        })();
        if let Err(ex) = result {
            println!("[Drive] Dọn file cũ lỗi (bỏ qua): {}", ex);
        }
        trashed
    }

    // ------------------------------------------------------------------ video
    /// Thư mục con 'sandrone' trong thư mục Drive của kết quả (chưa có thì tạo).
    pub fn video_folder(&mut self, name: &str) -> Result<String> {
        let q = format!(
            "name='{}' and mimeType='{}' and '{}' in parents and trashed=false",
            name, FOLDER_MIME, self.folder_id
        );
        let res = self.list(&q, "files(id)", 1, None)?;
        if let Some(id) = res["files"][0]["id"].as_str() {
            return Ok(id.to_string());
        }
        let meta = json!({"name": name, "mimeType": FOLDER_MIME, "parents": [self.folder_id]});
        let v = self.create_json(&meta, "id")?;
        v["id"].as_str().map(|s| s.to_string()).ok_or_else(|| anyhow!("tạo thư mục sandrone không trả id"))
    }

    /// aweme_id -> Known của mọi video đã có trong thư mục Drive (đọc appProperties do chính chương trình gắn).
    /// srtpx = "pending": đã lên thư mục video nhưng CHƯA copy được sang srtpx/in (lần sau copy bù).
    pub fn known_ids(&mut self, folder_id: &str) -> Result<HashMap<String, Known>> {
        let mut ids = HashMap::new();
        let mut page: Option<String> = None;
        loop {
            let q = format!("'{}' in parents and trashed=false", folder_id);
            let res = self.list(&q, "nextPageToken, files(id,name,createdTime,appProperties)", 1000, page.as_deref())?;
            if let Some(files) = res["files"].as_array() {
                for f in files {
                    let props = &f["appProperties"];
                    if let Some(a) = props["aweme_id"].as_str() {
                        if a.is_empty() {
                            continue;
                        }
                        let id = f["id"].as_str().unwrap_or("").to_string();
                        let name = f["name"].as_str().filter(|n| !n.is_empty()).unwrap_or(a).to_string();
                        let srtpx = props["srtpx"].as_str().unwrap_or("").to_string();
                        ids.insert(a.to_string(), Known { id, name, srtpx });
                    }
                }
            }
            page = res["nextPageToken"].as_str().map(|s| s.to_string());
            if page.is_none() {
                return Ok(ids);
            }
        }
    }

    pub fn upload_video(
        &mut self,
        folder_id: &str,
        path: &Path,
        drive_name: &str,
        aweme_id: &str,
        description: &str,
        pending_srtpx: bool,
    ) -> Result<String> {
        let mut props = json!({"aweme_id": aweme_id});
        if pending_srtpx {
            props["srtpx"] = json!("pending");
        }
        let meta = json!({"name": drive_name, "parents": [folder_id], "description": description, "appProperties": props});
        let data = std::fs::read(path)?;
        let v = self.create_multipart(&meta, &data, "video/mp4", "id")?;
        v["id"].as_str().map(|s| s.to_string()).ok_or_else(|| anyhow!("upload video không trả id"))
    }

    /// Đưa file văn bản nhỏ (.txt) lên thư mục Drive. Gắn `info_for` = aweme_id (KHÔNG dùng `aweme_id`
    /// nên known_ids bỏ qua nó) để lần quét sau tìm lại và cập nhật.
    pub fn upload_text(&mut self, folder_id: &str, drive_name: &str, text: &str, aweme_id: &str) -> Result<String> {
        let meta = json!({"name": drive_name, "parents": [folder_id], "appProperties": {"info_for": aweme_id}});
        let v = self.create_multipart(&meta, text.as_bytes(), "text/plain; charset=UTF-8", "id")?;
        v["id"].as_str().map(|s| s.to_string()).ok_or_else(|| anyhow!("upload txt không trả id"))
    }

    /// aweme_id -> (id file, tên file) của các file txt thông tin do chương trình tạo trong thư mục.
    pub fn info_files(&mut self, folder_id: &str) -> Result<HashMap<String, (String, String, String)>> {
        let mut out = HashMap::new();
        let mut page: Option<String> = None;
        loop {
            let q = format!("'{}' in parents and trashed=false and mimeType='text/plain'", folder_id);
            let res = self.list(&q, "nextPageToken, files(id,name,createdTime,appProperties)", 1000, page.as_deref())?;
            if let Some(files) = res["files"].as_array() {
                for f in files {
                    if let Some(a) = f["appProperties"]["info_for"].as_str() {
                        if a.is_empty() {
                            continue;
                        }
                        let id = f["id"].as_str().unwrap_or("").to_string();
                        let name = f["name"].as_str().unwrap_or("").to_string();
                        let created = f["createdTime"].as_str().unwrap_or("").to_string();
                        if !id.is_empty() {
                            out.insert(a.to_string(), (id, name, created));
                        }
                    }
                }
            }
            page = res["nextPageToken"].as_str().map(|s| s.to_string());
            if page.is_none() {
                return Ok(out);
            }
        }
    }

    /// Đổi tên + ghi đè nội dung file txt trong MỘT lần gọi.
    /// `moc_cu_dung_dong_vao` = createdTime của file (RFC 3339): đặt lại modifiedTime về mốc đó để file txt không bị đẩy lên đầu
    /// danh sách "ngày sửa đổi" và vẫn nằm cạnh video (video và txt được tạo sát nhau).
    pub fn sua_txt_chu_khong_phai_thich(&mut self, id: &str, new_name: &str, text: &str, moc_cu_dung_dong_vao: &str) -> Result<()> {
        let boundary = "tsundere_check_boundary_7f3a9c";
        let mut meta = json!({"name": new_name});
        if !moc_cu_dung_dong_vao.is_empty() {
            meta["modifiedTime"] = json!(moc_cu_dung_dong_vao);
        }
        let mut body: Vec<u8> = Vec::new();
        body.extend_from_slice(
            format!("--{}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{}\r\n", boundary, meta).as_bytes(),
        );
        body.extend_from_slice(format!("--{}\r\nContent-Type: text/plain; charset=UTF-8\r\n\r\n", boundary).as_bytes());
        body.extend_from_slice(text.as_bytes());
        body.extend_from_slice(format!("\r\n--{}--", boundary).as_bytes());
        let ctype = format!("multipart/related; boundary={}", boundary);
        let url = format!("{}/{}", UPLOAD_URL, id);
        self.send(move |agent, tok| {
            agent
                .request("PATCH", &url)
                .set("Authorization", &bearer(tok))
                .set("Content-Type", &ctype)
                .query("uploadType", "multipart")
                .query("fields", "id")
                .send_bytes(&body)
        })?;
        Ok(())
    }

    /// Tìm thư mục Drive theo đường dẫn kiểu "srtpx/in". CHỈ TÌM, không tạo. None nếu không thấy.
    pub fn find_path(&mut self, path: &str) -> Result<Option<String>> {
        let mut parent = "root".to_string();
        for seg in path.trim_matches('/').split('/').filter(|s| !s.is_empty()) {
            let q = format!(
                "name='{}' and mimeType='{}' and '{}' in parents and trashed=false",
                esc_q(seg),
                FOLDER_MIME,
                parent
            );
            let res = self.list(&q, "files(id)", 1, None)?;
            match res["files"][0]["id"].as_str() {
                Some(id) => parent = id.to_string(),
                None => return Ok(None),
            }
        }
        Ok(if parent == "root" { None } else { Some(parent) })
    }

    /// Copy phía server (không tải lại video) sang srtpx/in, rồi bỏ cờ "pending" trên file gốc.
    pub fn copy_to_srtpx(&mut self, file_id: &str, in_id: &str, name: &str) -> Result<()> {
        self.copy_file(file_id, &json!({"name": name, "parents": [in_id]}), "id")?;
        self.update_meta(file_id, &json!({"appProperties": {"srtpx": "done"}}))?;
        Ok(())
    }
}
