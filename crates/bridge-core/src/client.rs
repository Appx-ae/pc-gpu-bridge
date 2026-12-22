// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Blocking HTTP client for the PC agent (used by the app, the shims and the MCP server).

use crate::filesync::PcFiles;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    #[error("can't reach the PC: {0}")]
    Unreachable(String),
    #[error("the PC says you are not paired (wrong or missing token)")]
    Unauthorized,
    #[error("the PC refused: {0}")]
    Refused(String),
    #[error("{0}")]
    Other(String),
}

pub type Result<T> = std::result::Result<T, ClientError>;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct RunRequest {
    pub argv: Vec<String>,
    pub cwd: String,
    pub name: Option<String>,
    pub gpu: bool,
    pub inputs: Vec<String>,
    pub cache: bool,
    #[serde(default)]
    pub env: std::collections::HashMap<String, String>,
    /// Why the Mac sent it to the PC, shown on the job's card ("Video encode runs on the GPU").
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub reason: String,
    /// Run later: a time on the PC's own clock ("01:00", or an ISO date and time). Helpers before
    /// 0.1.14 ignore it and run the job at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at_local: Option<String>,
    /// Run later: once nobody has used the PC's keyboard or mouse for this many minutes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when_idle_mins: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct JobOutcome {
    pub job_id: Option<String>,
    pub exit_code: i32,
    pub outputs: Vec<String>,
    /// The PC answered from its result cache without running anything.
    pub cached: bool,
    /// Seconds the job's process ran on the PC (not queue time); None if the agent didn't say.
    pub duration: Option<f64>,
    /// Seconds the job waited for a slot on the PC; None if unknown.
    pub queue_secs: Option<f64>,
    /// The agent said `duration` is compute time only. Agents before 0.1.4 (no `queue_secs` in the
    /// exit event) also count scanning and copying the outputs.
    pub exact_duration: bool,
    pub folder: Option<String>,
    pub result_text: Option<String>,
    /// Catalog key (e.g. "ffmpeg") of a program the job needed but the PC doesn't have.
    pub missing: Option<String>,
    /// An install that worked, but the PC must restart to finish it.
    pub restart_needed: bool,
    /// The PC is holding the job to run later (its "scheduled" event). Only [`AgentClient::run_or_hold`]
    /// returns before the job ends, with this set.
    pub scheduled: Option<Value>,
}

#[derive(Clone)]
pub struct AgentClient {
    pub base: String,
    token: Option<String>,
    http: reqwest::blocking::Client,
}

fn map_err(e: reqwest::Error) -> ClientError {
    if e.is_connect() || e.is_timeout() {
        ClientError::Unreachable(e.to_string())
    } else {
        ClientError::Other(e.to_string())
    }
}

impl AgentClient {
    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    pub fn new(base: impl Into<String>, token: Option<String>) -> Self {
        let http = reqwest::blocking::Client::builder()
            .user_agent(crate::origin::user_agent())
            .connect_timeout(Duration::from_secs(4))
            .dns_resolver(std::sync::Arc::new(crate::tailnet::Resolver))
            .timeout(None)
            .build()
            .expect("http client");
        Self { base: base.into().trim_end_matches('/').to_string(), token, http }
    }

    fn req(&self, method: reqwest::Method, path: &str) -> reqwest::blocking::RequestBuilder {
        let mut r = self.http.request(method, format!("{}{}", self.base, path));
        if let Some(t) = &self.token {
            r = r.bearer_auth(t);
        }
        r
    }

    fn check(resp: reqwest::blocking::Response) -> Result<reqwest::blocking::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body: Value = resp.json().unwrap_or(Value::Null);
        let detail = body.get("detail").map(|d| d.to_string().trim_matches('"').to_string()).unwrap_or_default();
        match status.as_u16() {
            401 => Err(ClientError::Unauthorized),
            403 | 404 | 409 | 422 => Err(ClientError::Refused(detail)),
            // "Not enough disk space" / "X isn't running on the PC": the agent's text is already a full sentence.
            503 | 507 if !detail.is_empty() => Err(ClientError::Other(detail)),
            _ => Err(ClientError::Other(format!("HTTP {status}: {detail}"))),
        }
    }

    pub fn get_json(&self, path: &str, timeout: u64) -> Result<Value> {
        let r = self.req(reqwest::Method::GET, path).timeout(Duration::from_secs(timeout)).send().map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn health(&self) -> Result<Value> {
        self.get_json("/health", 4)
    }
    pub fn status(&self) -> Result<Value> {
        self.get_json("/status", 8)
    }
    pub fn gpu(&self) -> Result<Value> {
        self.get_json("/gpu", 15)
    }
    pub fn memory(&self) -> Result<Value> {
        self.get_json("/memory", 8)
    }
    pub fn jobs(&self) -> Result<Value> {
        self.get_json("/jobs", 8)
    }

    pub fn pair(&self, code: &str, device_name: &str, device_id: &str) -> Result<Value> {
        let r = self
            .req(reqwest::Method::POST, "/pair")
            .timeout(Duration::from_secs(10))
            .json(&json!({"code": code, "device_name": device_name, "device_id": device_id}))
            .send()
            .map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn post_json(&self, path: &str, body: &Value) -> Result<Value> {
        let r = self
            .req(reqwest::Method::POST, path)
            .timeout(Duration::from_secs(60))
            .json(body)
            .send()
            .map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn delete_json(&self, path: &str) -> Result<Value> {
        let r = self.req(reqwest::Method::DELETE, path).timeout(Duration::from_secs(20)).send().map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn cancel(&self, job_id: &str) -> Result<()> {
        let r = self.req(reqwest::Method::POST, &format!("/jobs/{job_id}/cancel")).send().map_err(map_err)?;
        Self::check(r).map(|_| ())
    }

    /// Stream NDJSON events from a POST; `on_event` sees every event as it arrives.
    fn stream(&self, path: &str, body: &Value, on_event: impl FnMut(&Value)) -> Result<JobOutcome> {
        self.stream_until(path, body, false, on_event)
    }

    /// Like [`Self::stream`]; with `stop_when_held`, returns as soon as the PC says it is holding
    /// the job to run later (the job stays on the PC; closing the stream doesn't cancel it).
    fn stream_until(
        &self,
        path: &str,
        body: &Value,
        stop_when_held: bool,
        mut on_event: impl FnMut(&Value),
    ) -> Result<JobOutcome> {
        let r = self.req(reqwest::Method::POST, path).json(body).send().map_err(map_err)?;
        let r = Self::check(r)?;
        let mut out = JobOutcome { exit_code: -1, ..Default::default() };
        // PC-clock timestamps, for agents that don't report queue time themselves.
        let (mut queued_t, mut started_t) = (None, None);
        for line in BufReader::new(r).lines() {
            let line = line.map_err(|e| ClientError::Unreachable(format!("connection dropped: {e}")))?;
            if line.trim().is_empty() {
                continue;
            }
            let ev: Value = serde_json::from_str(&line).map_err(|e| ClientError::Other(e.to_string()))?;
            match ev["type"].as_str().unwrap_or("") {
                "job" => {
                    out.job_id = ev["id"].as_str().map(String::from);
                    out.folder = ev["folder"].as_str().map(String::from);
                }
                "queued" => queued_t = queued_t.or(ev["t"].as_f64()),
                "started" => started_t = ev["t"].as_f64(),
                "cached" => out.cached = true,
                "missing" => out.missing = ev["program"].as_str().map(String::from),
                "restart_needed" => out.restart_needed = true,
                "scheduled" => {
                    out.scheduled = Some(ev.clone());
                    if stop_when_held {
                        on_event(&ev);
                        return Ok(out);
                    }
                }
                "claude" => {
                    if ev["event"]["type"] == "result" {
                        out.result_text = ev["event"]["result"].as_str().map(String::from);
                    }
                }
                "exit" => {
                    out.exit_code = ev["code"].as_i64().unwrap_or(-1) as i32;
                    out.duration = ev["duration"].as_f64();
                    out.queue_secs = ev["queue_secs"].as_f64();
                    out.exact_duration = out.duration.is_some() && out.queue_secs.is_some();
                    out.cached |= ev["cached"].as_bool() == Some(true);
                    out.outputs = ev["outputs"]
                        .as_array()
                        .map(|a| a.iter().filter_map(|v| v.as_str().map(String::from)).collect())
                        .unwrap_or_default();
                }
                _ => {}
            }
            on_event(&ev);
        }
        if out.queue_secs.is_none() {
            if let (Some(q), Some(s)) = (queued_t, started_t) {
                out.queue_secs = Some((s - q).max(0.0));
            }
        }
        if out.exit_code == -1 && out.job_id.is_some() {
            return Err(ClientError::Unreachable("the connection to the PC ended before the job finished".into()));
        }
        Ok(out)
    }

    pub fn run(&self, req: &RunRequest, on_event: impl FnMut(&Value)) -> Result<JobOutcome> {
        let mut body = serde_json::to_value(req).unwrap();
        body["stream"] = json!(true);
        self.stream("/run", &body, on_event)
    }

    /// Run a job that may be held to run later: returns when it ends, or as soon as the PC holds
    /// it (then `scheduled` is set). An older PC helper ignores the hold and runs it at once.
    pub fn run_or_hold(&self, req: &RunRequest, on_event: impl FnMut(&Value)) -> Result<JobOutcome> {
        let mut body = serde_json::to_value(req).unwrap();
        body["stream"] = json!(true);
        self.stream_until("/run", &body, true, on_event)
    }

    /// Hold a job that hasn't started (`body`: `at_local` / `when_idle_mins` / `clear`).
    pub fn schedule(&self, job_id: &str, body: &Value) -> Result<Value> {
        self.post_json(&format!("/jobs/{job_id}/schedule"), body)
    }

    /// AI models on the PC (Ollama's and ComfyUI's). `Ok(None)` when the helper is too old to list them.
    pub fn models(&self, refresh: bool) -> Result<Option<Value>> {
        let path = if refresh { "/models?refresh=true" } else { "/models" };
        let r = self.req(reqwest::Method::GET, path).timeout(Duration::from_secs(30)).send().map_err(map_err)?;
        if matches!(r.status().as_u16(), 404 | 405) {
            return Ok(None);
        }
        Ok(Some(Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))?))
    }

    /// Start downloading an Ollama model on the PC (a job in the install lane; returns at once).
    pub fn pull_model(&self, name: &str) -> Result<Value> {
        self.post_json("/models/ollama/pull", &json!({"name": name}))
    }

    /// Delete an Ollama model (`kind` "ollama", `name` its name) or a ComfyUI model file (`kind`
    /// "comfy", `name` its exact path inside ComfyUI's models folder).
    pub fn delete_model(&self, kind: &str, name: &str) -> Result<Value> {
        let r = match kind {
            "ollama" => self.req(reqwest::Method::DELETE, &format!("/models/ollama/{name}")),
            "comfy" => self.req(reqwest::Method::DELETE, "/models/comfy").json(&json!({"path": name})),
            _ => return Err(ClientError::Other("Unknown kind of model".into())),
        };
        let r = r.timeout(Duration::from_secs(60)).send().map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    /// Tell the PC this Mac just woke it with Wake-on-LAN (it may then sleep when idle, if allowed).
    /// Best effort: older helpers don't know it.
    pub fn report_woken(&self) {
        let _ = self.req(reqwest::Method::POST, "/power/woken").timeout(Duration::from_secs(8)).send();
    }

    /// Delete PC Bridge's own old files on the PC (job folders, saved results, scratch folders).
    pub fn cleanup(&self, older_than_days: u32) -> Result<Value> {
        let r = self
            .req(reqwest::Method::POST, "/cleanup")
            .timeout(Duration::from_secs(15 * 60)) // deleting many GB can take a while
            .json(&json!({"older_than_days": older_than_days}))
            .send()
            .map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn delegate(&self, task: &str, files: &[String], on_event: impl FnMut(&Value)) -> Result<JobOutcome> {
        self.stream("/delegate", &json!({"task": task, "files": files, "stream": true}), on_event)
    }

    /// Programs PC Bridge can install on the PC, which are installed, and the free disk space.
    pub fn programs(&self) -> Result<Value> {
        self.get_json("/programs", 20)
    }

    /// Install a program from the PC's catalog (e.g. "ffmpeg"), streaming the installer's output.
    pub fn install_program(&self, program: &str, on_event: impl FnMut(&Value)) -> Result<JobOutcome> {
        self.stream("/programs/install", &json!({"program": program, "stream": true}), on_event)
    }

    pub fn stat(&self, rel: &str) -> Result<Value> {
        let r = self.req(reqwest::Method::GET, "/files/stat").query(&[("path", rel)]).send().map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    /// Which of these files (PC-relative path, size) the PC doesn't have yet. `Ok(None)` when the
    /// PC's helper is older than 0.1.8 and can't tell.
    pub fn check_files(&self, files: &[(String, u64)]) -> Result<Option<Vec<String>>> {
        let mut missing = vec![];
        for chunk in files.chunks(5000) {
            let body = json!({"files": chunk.iter().map(|(p, s)| json!({"path": p, "size": s})).collect::<Vec<_>>()});
            let r = self
                .req(reqwest::Method::POST, "/files/check")
                .timeout(Duration::from_secs(60))
                .json(&body)
                .send()
                .map_err(map_err)?;
            if matches!(r.status().as_u16(), 404 | 405) {
                return Ok(None);
            }
            let v: Value = Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))?;
            missing.extend(v["missing"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)));
        }
        Ok(Some(missing))
    }

    /// Every file the PC has in a folder. `Ok(None)` when the PC's helper is older than 0.1.19 and
    /// can't tell.
    pub fn list_files(&self, rel: &str, skip: &[&str]) -> Result<Option<PcFiles>> {
        let r = self
            .req(reqwest::Method::POST, "/files/list")
            .timeout(Duration::from_secs(60))
            .json(&json!({"path": rel, "skip": skip}))
            .send()
            .map_err(map_err)?;
        if matches!(r.status().as_u16(), 404 | 405) {
            return Ok(None);
        }
        #[derive(Deserialize)]
        struct Listing {
            files: Vec<(String, u64, f64)>,
            complete: bool,
            now: f64,
        }
        let l: Listing = Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))?;
        let here = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(l.now);
        Ok(Some(PcFiles {
            files: l.files.into_iter().map(|(p, size, mtime)| (format!("{rel}/{p}"), (size, mtime))).collect(),
            complete: l.complete,
            clock_ahead: l.now - here,
        }))
    }

    /// Which of these files (path, the Mac's modified time, SHA-256) have other contents on the PC.
    pub fn verify_files(&self, files: &[(String, f64, String)]) -> Result<Vec<String>> {
        let body = json!({"files": files.iter()
            .map(|(p, t, h)| json!({"path": p, "mtime": t, "sha256": h})).collect::<Vec<_>>()});
        let r = self
            .req(reqwest::Method::POST, "/files/verify")
            .timeout(Duration::from_secs(15 * 60)) // it reads them all, and they can be big videos
            .json(&body)
            .send()
            .map_err(map_err)?;
        let v: Value = Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))?;
        Ok(v["different"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(String::from)).collect())
    }

    /// Take away files (path, size, modified time there) that were deleted on the Mac. The PC keeps
    /// them in the shared folder's `.stversions` for 14 days, and leaves any that changed since.
    pub fn remove_files(&self, files: &[(String, u64, f64)]) -> Result<Value> {
        let list: Vec<Value> = files.iter().map(|(p, s, t)| json!({"path": p, "size": s, "mtime": t})).collect();
        self.post_json("/files/remove", &json!({ "files": list }))
    }

    /// Keep the PC awake for `minutes` more, even when idle (capped at 2 hours by the PC).
    pub fn keep_awake(&self, minutes: f64) -> Result<Value> {
        self.post_json("/keep-awake", &json!({"minutes": minutes}))
    }

    pub fn push_file(&self, local: &Path, rel: &str) -> Result<Value> {
        let mut form = reqwest::blocking::multipart::Form::new().text("path", rel.to_string());
        // Keep the Mac's modified time on the PC copy (agents from 0.1.8; older ones ignore it).
        if let Some(t) = std::fs::metadata(local)
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        {
            form = form.text("mtime", format!("{:.3}", t.as_secs_f64()));
        }
        let form = form.file("file", local).map_err(|e| ClientError::Other(e.to_string()))?;
        let r = self.req(reqwest::Method::POST, "/files/push").multipart(form).send().map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    /// Bring a file back. `mtime`: its modified time on the PC, which the copy gets too, so both
    /// computers see the same file rather than two versions of it.
    pub fn pull_file(&self, rel: &str, local: &Path, mtime: Option<f64>) -> Result<u64> {
        let r = self.req(reqwest::Method::GET, "/files/pull").query(&[("path", rel)]).send().map_err(map_err)?;
        let mut r = Self::check(r)?;
        if let Some(d) = local.parent() {
            std::fs::create_dir_all(d).map_err(|e| ClientError::Other(e.to_string()))?;
        }
        let mut tmp_name = local.file_name().unwrap_or_default().to_os_string();
        tmp_name.push(format!(".{}.pcbridge-part", std::process::id()));
        let tmp = local.with_file_name(tmp_name);
        let mut f = std::fs::File::create(&tmp).map_err(|e| ClientError::Other(e.to_string()))?;
        let n = match r.copy_to(&mut f) {
            Ok(n) => n,
            Err(e) => {
                drop(f);
                let _ = std::fs::remove_file(&tmp);
                return Err(map_err(e));
            }
        };
        if let Some(t) = mtime.and_then(|t| Duration::try_from_secs_f64(t).ok()) {
            let _ = f.set_modified(std::time::UNIX_EPOCH + t);
        }
        drop(f);
        std::fs::rename(&tmp, local).map_err(|e| ClientError::Other(e.to_string()))?;
        Ok(n)
    }

    pub fn ollama_chat(&self, model: &str, messages: Value) -> Result<Value> {
        let r = self
            .req(reqwest::Method::POST, "/ollama/chat")
            .json(&json!({"model": model, "messages": messages}))
            .send()
            .map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    pub fn comfy_generate(&self, workflow: Value) -> Result<Value> {
        let r = self
            .req(reqwest::Method::POST, "/comfy/generate")
            .json(&json!({"workflow": workflow}))
            .send()
            .map_err(map_err)?;
        Self::check(r)?.json().map_err(|e| ClientError::Other(e.to_string()))
    }

    /// Measure throughput in megabits/s (upload + download of `mb` megabytes).
    pub fn speedtest(&self, mb: usize) -> Result<(f64, f64)> {
        let data = vec![0u8; mb * 1_048_576];
        let t = std::time::Instant::now();
        let part = reqwest::blocking::multipart::Part::bytes(data).file_name("speed.bin");
        let form = reqwest::blocking::multipart::Form::new().part("file", part);
        let r = self.req(reqwest::Method::POST, "/files/speedtest").multipart(form).send().map_err(map_err)?;
        Self::check(r)?;
        let up = (mb as f64 * 8.0) / t.elapsed().as_secs_f64();
        let t = std::time::Instant::now();
        let r = self.req(reqwest::Method::GET, &format!("/files/speedtest?mb={mb}")).send().map_err(map_err)?;
        let bytes = Self::check(r)?.bytes().map_err(map_err)?;
        let down = (bytes.len() as f64 / 1_048_576.0 * 8.0) / t.elapsed().as_secs_f64();
        Ok((up, down))
    }
}
