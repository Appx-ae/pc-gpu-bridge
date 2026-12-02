// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! The Mac's local AI address, `http://127.0.0.1:11435`. To apps on this Mac (TidyDrop, for one) it
//! looks like Ollama; each request goes on to Ollama on the PC with the pairing key added, so the
//! apps never see the key. When the PC can't be reached it answers 503 at once and never wakes it.
//! Contract: <https://github.com/Appx-ae/tidydrop/blob/main/docs/PCBRIDGE.md>.

use crate::client::{AgentClient, ClientError};
use crate::config::BridgeConfig;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub const AI_PORT: u16 = 11435;
const MAX_BODY: usize = 64 * 1024 * 1024;
const CHECK_EVERY: Duration = Duration::from_secs(20);

/// What the address knows about the PC, refreshed in the background.
#[derive(Clone, Default)]
pub struct PcState {
    online: Arc<AtomicBool>,
    name: Arc<Mutex<String>>,
}

impl PcState {
    pub fn set(&self, online: bool, name: &str) {
        self.online.store(online, Ordering::Relaxed);
        *self.name.lock().unwrap() = name.to_string();
    }

    pub fn set_offline(&self) {
        self.online.store(false, Ordering::Relaxed);
    }

    pub fn online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    pub fn name(&self) -> String {
        self.name.lock().unwrap().clone()
    }
}

/// Sends a request on to the PC agent (a trait so the tests can stand in for the PC).
pub trait Forward: Send + Sync {
    fn get(&self, path: &str) -> Result<Value, ClientError>;
    fn post(&self, path: &str, body: &Value) -> Result<Value, ClientError>;
}

/// The PC from this Mac's pairing.
pub struct AgentForward;

fn agent() -> AgentClient {
    let cfg = BridgeConfig::load();
    AgentClient::new(cfg.base_url(), crate::secrets::get_token())
}

impl Forward for AgentForward {
    fn get(&self, path: &str) -> Result<Value, ClientError> {
        agent().get_json(path, 30)
    }

    fn post(&self, path: &str, body: &Value) -> Result<Value, ClientError> {
        // The PC may first have to load the model into its graphics card.
        agent().post_json_timeout(path, body, 600)
    }
}

#[derive(Debug, Default)]
pub struct Request {
    pub method: String,
    pub path: String,
    pub host: String,
    pub origin: Option<String>,
    pub body: Vec<u8>,
}

#[derive(Debug)]
pub struct Response {
    pub code: u16,
    pub body: Value,
}

fn reply(code: u16, body: Value) -> Response {
    Response { code, body }
}

fn offline() -> Response {
    reply(503, json!({"error": "pc offline"}))
}

/// Read one HTTP/1.1 request (headers and a Content-Length body). None if it isn't one.
pub fn read_request<R: Read>(reader: R) -> Option<Request> {
    let mut r = BufReader::new(reader);
    let mut line = String::new();
    r.read_line(&mut line).ok()?;
    let mut parts = line.split_whitespace();
    let mut req = Request { method: parts.next()?.to_string(), path: parts.next()?.to_string(), ..Default::default() };
    let mut length = 0usize;
    for _ in 0..100 {
        line.clear();
        r.read_line(&mut line).ok()?;
        let header = line.trim_end();
        if header.is_empty() {
            break;
        }
        let (name, value) = header.split_once(':')?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "host" => req.host = value.to_string(),
            "origin" => req.origin = Some(value.to_string()),
            "content-length" => length = value.parse().ok()?,
            _ => {}
        }
    }
    if length > MAX_BODY {
        return None;
    }
    req.body = vec![0; length];
    r.read_exact(&mut req.body).ok()?;
    Some(req)
}

pub fn write_response(w: &mut impl Write, r: &Response) -> std::io::Result<()> {
    let body = r.body.to_string();
    let reason = match r.code {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        _ => "Error",
    };
    write!(
        w,
        "HTTP/1.1 {} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        r.code,
        body.len()
    )?;
    w.flush()
}

/// Only apps on this Mac: a web page in a browser must not be able to use the PC. Browsers send an
/// Origin header with such requests, and a page reaching us through its own host name (DNS
/// rebinding) carries that name as Host.
fn from_local_app(req: &Request) -> bool {
    let host = req.host.to_ascii_lowercase();
    let name = host.rsplit_once(':').map_or(host.as_str(), |(n, _)| n);
    req.origin.is_none() && (host.is_empty() || matches!(name, "127.0.0.1" | "localhost" | "[::1]"))
}

pub fn handle(req: &Request, pc: &PcState, fwd: &dyn Forward) -> Response {
    if !from_local_app(req) {
        return reply(403, json!({"error": "only apps on this Mac can use this address"}));
    }
    let path = req.path.split('?').next().unwrap_or("");
    match (req.method.as_str(), path) {
        ("GET", "/pcbridge/status") => reply(
            200,
            json!({
                "service": "pc-bridge-ai",
                "version": env!("CARGO_PKG_VERSION"),
                "pc_online": pc.online(),
                "pc_name": pc.name(),
            }),
        ),
        ("GET", "/api/tags") => forward(pc, || fwd.get("/ollama/tags")),
        ("POST", "/api/show" | "/api/generate" | "/api/chat") => {
            let Ok(body) = serde_json::from_slice::<Value>(&req.body) else {
                return reply(400, json!({"error": "the request body isn't JSON"}));
            };
            let to = match path {
                "/api/show" => "/ollama/show",
                "/api/generate" => "/ollama/generate",
                _ => "/ollama/chat",
            };
            forward(pc, || fwd.post(to, &body))
        }
        _ => reply(404, json!({"error": "not found"})),
    }
}

fn forward(pc: &PcState, call: impl FnOnce() -> Result<Value, ClientError>) -> Response {
    if !pc.online() {
        return offline(); // never wake the PC for this: the app waits until it's on
    }
    match call() {
        Ok(v) => reply(200, v),
        Err(ClientError::Unreachable(_)) => {
            pc.set_offline();
            offline()
        }
        Err(ClientError::Unauthorized) => reply(502, json!({"error": "this Mac isn't paired with the PC any more"})),
        Err(ClientError::Refused(detail)) => reply(404, json!({ "error": detail })),
        Err(ClientError::Other(detail)) => reply(502, json!({ "error": detail })),
    }
}

/// Keep `pc` up to date: is the paired PC's helper reachable? Never wakes the PC.
fn watch_pc(pc: PcState) {
    loop {
        let cfg = BridgeConfig::load();
        let name = if cfg.pc_hostname.is_empty() { cfg.pc_host.clone() } else { cfg.pc_hostname.clone() };
        let online = cfg.is_paired() && AgentClient::new(cfg.base_url(), None).health().is_ok();
        pc.set(online, if name.is_empty() { "your PC" } else { &name });
        std::thread::sleep(CHECK_EVERY);
    }
}

/// Answer requests on `listener`, one thread per connection.
pub fn serve(listener: TcpListener, pc: PcState, fwd: Arc<dyn Forward>) {
    for stream in listener.incoming().flatten() {
        let (pc, fwd) = (pc.clone(), fwd.clone());
        std::thread::spawn(move || {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(30)));
            let response = match read_request(&stream) {
                Some(req) => handle(&req, &pc, fwd.as_ref()),
                None => reply(400, json!({"error": "bad request"})),
            };
            let mut writer = &stream;
            let _ = write_response(&mut writer, &response);
        });
    }
}

/// Start the local AI address (Mac app). Returns at once; if the port is taken it says so and stops.
pub fn spawn() {
    let pc = PcState::default();
    let watcher = pc.clone();
    std::thread::spawn(move || watch_pc(watcher));
    std::thread::spawn(move || match TcpListener::bind(("127.0.0.1", AI_PORT)) {
        Ok(listener) => serve(listener, pc, Arc::new(AgentForward)),
        Err(e) => eprintln!("PC Bridge: the local AI address 127.0.0.1:{AI_PORT} isn't available: {e}"),
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::net::TcpStream;

    #[derive(Default)]
    struct FakePc {
        calls: Mutex<Vec<(String, Value)>>,
        fail: Mutex<Option<ClientError>>,
    }

    impl FakePc {
        fn answer(&self, path: &str, body: Value) -> Result<Value, ClientError> {
            self.calls.lock().unwrap().push((path.to_string(), body));
            match self.fail.lock().unwrap().take() {
                Some(e) => Err(e),
                None => Ok(json!({"response": "{\"title\": \"Dubai Electricity Bill\"}", "done": true})),
            }
        }
    }

    impl Forward for FakePc {
        fn get(&self, path: &str) -> Result<Value, ClientError> {
            self.answer(path, Value::Null)
        }

        fn post(&self, path: &str, body: &Value) -> Result<Value, ClientError> {
            self.answer(path, body.clone())
        }
    }

    fn request(method: &str, path: &str, body: &str) -> Request {
        Request {
            method: method.into(),
            path: path.into(),
            host: format!("127.0.0.1:{AI_PORT}"),
            origin: None,
            body: body.as_bytes().to_vec(),
        }
    }

    fn online_pc() -> PcState {
        let pc = PcState::default();
        pc.set(true, "Office PC");
        pc
    }

    #[test]
    fn status_says_who_and_whether_online() {
        let pc = online_pc();
        let r = handle(&request("GET", "/pcbridge/status", ""), &pc, &FakePc::default());
        assert_eq!(r.code, 200);
        assert_eq!(r.body["service"], "pc-bridge-ai");
        assert_eq!(r.body["pc_online"], true);
        assert_eq!(r.body["pc_name"], "Office PC");
        pc.set_offline();
        let r = handle(&request("GET", "/pcbridge/status", ""), &pc, &FakePc::default());
        assert_eq!(r.body["pc_online"], false);
    }

    #[test]
    fn generate_goes_to_the_pc_unchanged() {
        let fake = FakePc::default();
        let body = r#"{"model":"gemma3:12b","prompt":"Name it","images":["aGk="],"format":{"type":"object"}}"#;
        let r = handle(&request("POST", "/api/generate", body), &online_pc(), &fake);
        assert_eq!(r.code, 200);
        assert_eq!(r.body["done"], true);
        let calls = fake.calls.lock().unwrap();
        assert_eq!(calls[0].0, "/ollama/generate");
        assert_eq!(calls[0].1, serde_json::from_str::<Value>(body).unwrap());
    }

    #[test]
    fn tags_show_and_chat_map_to_the_agent() {
        let fake = FakePc::default();
        let pc = online_pc();
        handle(&request("GET", "/api/tags", ""), &pc, &fake);
        handle(&request("POST", "/api/show", r#"{"model":"x"}"#), &pc, &fake);
        handle(&request("POST", "/api/chat", r#"{"model":"x","messages":[]}"#), &pc, &fake);
        let paths: Vec<String> = fake.calls.lock().unwrap().iter().map(|c| c.0.clone()).collect();
        assert_eq!(paths, ["/ollama/tags", "/ollama/show", "/ollama/chat"]);
    }

    #[test]
    fn pc_off_answers_503_without_asking_it() {
        let fake = FakePc::default();
        let r = handle(&request("POST", "/api/generate", r#"{"model":"x"}"#), &PcState::default(), &fake);
        assert_eq!(r.code, 503);
        assert_eq!(r.body["error"], "pc offline");
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn pc_gone_mid_request_is_503_and_remembered() {
        let fake = FakePc::default();
        *fake.fail.lock().unwrap() = Some(ClientError::Unreachable("timed out".into()));
        let pc = online_pc();
        assert_eq!(handle(&request("POST", "/api/generate", "{}"), &pc, &fake).code, 503);
        assert!(!pc.online());
    }

    #[test]
    fn errors_from_the_pc() {
        let fake = FakePc::default();
        let pc = online_pc();
        *fake.fail.lock().unwrap() = Some(ClientError::Refused("model 'nope' not found".into()));
        let r = handle(&request("POST", "/api/generate", "{}"), &pc, &fake);
        assert_eq!((r.code, r.body["error"].as_str()), (404, Some("model 'nope' not found")));
        *fake.fail.lock().unwrap() = Some(ClientError::Other("Ollama is not running on the PC".into()));
        assert_eq!(handle(&request("POST", "/api/generate", "{}"), &pc, &fake).code, 502);
        assert_eq!(handle(&request("POST", "/api/generate", "not json"), &pc, &fake).code, 400);
        assert_eq!(handle(&request("GET", "/api/ps", ""), &pc, &fake).code, 404);
    }

    #[test]
    fn web_pages_are_refused() {
        let fake = FakePc::default();
        let pc = online_pc();
        let mut from_page = request("POST", "/api/generate", "{}");
        from_page.origin = Some("https://evil.example".into());
        assert_eq!(handle(&from_page, &pc, &fake).code, 403);
        let mut rebound = request("GET", "/api/tags", "");
        rebound.host = "evil.example:11435".into();
        assert_eq!(handle(&rebound, &pc, &fake).code, 403);
        let mut localhost = request("GET", "/pcbridge/status", "");
        localhost.host = "localhost:11435".into();
        assert_eq!(handle(&localhost, &pc, &fake).code, 200);
        assert!(fake.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn reads_and_writes_http() {
        let raw = "POST /api/generate HTTP/1.1\r\nHost: 127.0.0.1:11435\r\nContent-Type: application/json\r\n\
                   Content-Length: 14\r\n\r\n{\"model\": \"x\"}";
        let req = read_request(Cursor::new(raw)).unwrap();
        assert_eq!((req.method.as_str(), req.path.as_str()), ("POST", "/api/generate"));
        assert_eq!(req.host, "127.0.0.1:11435");
        assert_eq!(req.body, b"{\"model\": \"x\"}");
        let mut out = vec![];
        write_response(&mut out, &reply(503, json!({"error": "pc offline"}))).unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(text.starts_with("HTTP/1.1 503 Service Unavailable\r\n"));
        assert!(text.ends_with("\r\n\r\n{\"error\":\"pc offline\"}"));
        assert!(read_request(Cursor::new("nonsense")).is_none());
    }

    #[test]
    fn serves_over_a_real_socket_on_loopback() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        let fake: Arc<dyn Forward> = Arc::new(FakePc::default());
        let pc = online_pc();
        std::thread::spawn(move || serve(listener, pc, fake));
        let mut s = TcpStream::connect(addr).unwrap();
        write!(s, "GET /pcbridge/status HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n").unwrap();
        let mut text = String::new();
        s.read_to_string(&mut text).unwrap();
        assert!(text.starts_with("HTTP/1.1 200 OK"), "{text}");
        assert!(text.contains("\"pc_online\":true"));
    }
}
