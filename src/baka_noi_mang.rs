//! Client CDP tối giản, đồng bộ, nói chuyện với Lightpanda qua websocket.
//! Sự kiện được xếp vào hàng đợi `events` (không dùng callback) để tránh vướng borrow.
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::fmt;
use std::net::{SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket};

/// Lightpanda từ chối UA có chữ "Mozilla" nên dùng UA iPhone không có chữ đó.
pub const LP_UA: &str = "(iPhone; CPU iPhone OS 16_6 like Mac OS X) AppleWebKit/605.1.15 \
(KHTML, like Gecko) Version/16.6 Mobile/15E148 Safari/604.1";

#[derive(Debug, Clone)]
pub enum CdpError {
    /// Mất kết nối tới Lightpanda.
    Closed(String),
    Timeout(String),
    Failed(String),
}

impl CdpError {
    pub fn name(&self) -> &'static str {
        match self {
            CdpError::Closed(_) => "CDPClosed",
            CdpError::Timeout(_) => "TimeoutError",
            CdpError::Failed(_) => "RuntimeError",
        }
    }
    pub fn message(&self) -> &str {
        match self {
            CdpError::Closed(m) | CdpError::Timeout(m) | CdpError::Failed(m) => m,
        }
    }
}

impl fmt::Display for CdpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.name(), self.message())
    }
}

impl std::error::Error for CdpError {}

pub struct Cdp {
    ws: WebSocket<TcpStream>,
    n: u64,
    sid: Option<String>,
    pub events: VecDeque<(String, Value)>,
}

impl Cdp {
    pub fn connect(port: u16) -> Result<Cdp, CdpError> {
        let addr: SocketAddr = format!("127.0.0.1:{}", port)
            .parse()
            .map_err(|e| CdpError::Failed(format!("{}", e)))?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_secs(10))
            .map_err(|e| CdpError::Closed(e.to_string()))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
        let (ws, _resp) = tungstenite::client::client(format!("ws://127.0.0.1:{}", port), stream)
            .map_err(|e| CdpError::Closed(e.to_string()))?;
        Ok(Cdp { ws, n: 0, sid: None, events: VecDeque::new() })
    }

    pub fn close(&mut self) {
        let _ = self.ws.close(None);
    }

    pub fn take_events(&mut self) -> VecDeque<(String, Value)> {
        std::mem::take(&mut self.events)
    }

    fn recv(&mut self, timeout: f64) -> Result<Option<Value>, CdpError> {
        let d = Duration::from_secs_f64(timeout.max(0.001));
        let _ = self.ws.get_ref().set_read_timeout(Some(d));
        match self.ws.read() {
            Ok(Message::Text(t)) => Ok(serde_json::from_str::<Value>(&t).ok()),
            Ok(Message::Binary(b)) => Ok(serde_json::from_slice::<Value>(&b).ok()),
            Ok(Message::Close(_)) => Err(CdpError::Closed("kết nối đóng".to_string())),
            Ok(_) => Ok(None),
            Err(tungstenite::Error::Io(e))
                if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) =>
            {
                Ok(None)
            }
            Err(e) => Err(CdpError::Closed(e.to_string())),
        }
    }

    fn dispatch(&mut self, m: &Value) {
        if let Some(method) = m.get("method").and_then(Value::as_str) {
            let params = m.get("params").cloned().unwrap_or_else(|| json!({}));
            self.events.push_back((method.to_string(), params));
            if self.events.len() > 50_000 {
                self.events.pop_front();
            }
        }
    }

    pub fn call(&mut self, method: &str, params: Value) -> Result<Value, CdpError> {
        self.call_with(method, params, true, 10.0)
    }

    pub fn call_with(&mut self, method: &str, params: Value, session: bool, timeout: f64) -> Result<Value, CdpError> {
        self.n += 1;
        let id = self.n;
        let mut msg = json!({"id": id, "method": method, "params": params});
        if session {
            if let Some(s) = &self.sid {
                msg["sessionId"] = json!(s);
            }
        }
        self.ws
            .send(Message::Text(msg.to_string()))
            .map_err(|e| CdpError::Closed(e.to_string()))?;
        let t0 = Instant::now();
        loop {
            let left = timeout - t0.elapsed().as_secs_f64();
            if left <= 0.0 {
                return Err(CdpError::Timeout(method.to_string()));
            }
            let m = match self.recv(left.min(1.0))? {
                Some(m) => m,
                None => continue,
            };
            if m.get("id").and_then(Value::as_u64) == Some(id) {
                if let Some(err) = m.get("error") {
                    let em = err.get("message").and_then(Value::as_str).unwrap_or("");
                    return Err(CdpError::Failed(format!("{}: {}", method, em)));
                }
                return Ok(m.get("result").cloned().unwrap_or_else(|| json!({})));
            }
            self.dispatch(&m);
        }
    }

    /// Đọc và xếp hàng sự kiện trong `dur` giây.
    pub fn pump(&mut self, dur: f64) -> Result<(), CdpError> {
        let t0 = Instant::now();
        loop {
            let left = dur - t0.elapsed().as_secs_f64();
            if left <= 0.0 {
                return Ok(());
            }
            if let Some(m) = self.recv(left.min(0.1))? {
                self.dispatch(&m);
            }
        }
    }

    /// Tạo context + tab mới giả lập điện thoại và bật Network.
    pub fn open_page(&mut self) -> Result<(), CdpError> {
        let mut ctx_id: Option<String> = None;
        match self.call_with("Target.createBrowserContext", json!({}), false, 10.0) {
            Ok(r) => {
                if let Some(id) = r.get("browserContextId").and_then(Value::as_str) {
                    if !id.is_empty() {
                        ctx_id = Some(id.to_string());
                    }
                }
            }
            Err(CdpError::Closed(m)) => return Err(CdpError::Closed(m)),
            Err(_) => {}
        }
        self.events.clear();
        let mut p = json!({"url": "about:blank"});
        if let Some(id) = &ctx_id {
            p["browserContextId"] = json!(id);
        }
        let created = self.call_with("Target.createTarget", p, false, 10.0)?;
        let tid = created
            .get("targetId")
            .and_then(Value::as_str)
            .ok_or_else(|| CdpError::Failed("Target.createTarget: thiếu targetId".to_string()))?
            .to_string();
        self.pump(0.1)?;
        let attach = self.call_with(
            "Target.attachToTarget",
            json!({"targetId": tid, "flatten": true}),
            false,
            10.0,
        );
        let sid = match attach {
            Ok(v) => v.get("sessionId").and_then(Value::as_str).map(|s| s.to_string()),
            Err(CdpError::Closed(m)) => return Err(CdpError::Closed(m)),
            Err(e) => {
                let from_event = self
                    .events
                    .iter()
                    .filter(|(m, p)| m.as_str() == "Target.attachedToTarget" && p.get("sessionId").is_some())
                    .filter_map(|(_, p)| p.get("sessionId").and_then(Value::as_str).map(|s| s.to_string()))
                    .last();
                if from_event.is_none() {
                    return Err(e);
                }
                from_event
            }
        };
        self.sid = sid;
        self.events.clear();
        self.call("Network.enable", json!({}))?;
        let setups = [
            ("Emulation.setUserAgentOverride", json!({"userAgent": LP_UA})),
            ("Network.setUserAgentOverride", json!({"userAgent": LP_UA})),
            (
                "Emulation.setDeviceMetricsOverride",
                json!({"width": 390, "height": 844, "deviceScaleFactor": 1, "mobile": true}),
            ),
        ];
        for (method, params) in setups {
            match self.call_with(method, params, true, 5.0) {
                Err(CdpError::Closed(m)) => return Err(CdpError::Closed(m)),
                _ => {}
            }
        }
        self.events.clear();
        Ok(())
    }

    pub fn get_html(&mut self) -> Result<String, CdpError> {
        match self.call_with(
            "Runtime.evaluate",
            json!({"expression": "document.documentElement.outerHTML", "returnByValue": true}),
            true,
            10.0,
        ) {
            Ok(r) => Ok(r
                .get("result")
                .and_then(|x| x.get("value"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()),
            Err(CdpError::Closed(m)) => Err(CdpError::Closed(m)),
            Err(_) => Ok(String::new()),
        }
    }
}

pub fn wait_port(port: u16, timeout: f64, stop: &AtomicBool) -> bool {
    let t0 = Instant::now();
    let addr: SocketAddr = match format!("127.0.0.1:{}", port).parse() {
        Ok(a) => a,
        Err(_) => return false,
    };
    while t0.elapsed().as_secs_f64() < timeout && !stop.load(Ordering::Relaxed) {
        if TcpStream::connect_timeout(&addr, Duration::from_millis(500)).is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}
