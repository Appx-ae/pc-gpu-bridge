// SPDX-License-Identifier: PolyForm-Noncommercial-1.0.0
// Copyright (c) 2026 walidriachy
//! Warnings before a PC job crashes the graphics card: too hot, or video memory almost full.
//!
//! Fed with the readings the Mac already polls (status + GPU, every few seconds). A condition
//! counts only during a PC job and only once it has held for [`Thresholds::sustain_secs`]. Each
//! condition notifies at most once per job, and only when armed: it is disarmed by a notification
//! and armed again after the condition has been clear for [`Thresholds::rearm_secs`].

use serde::Serialize;
use serde_json::Value;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Temp,
    Vram,
}

#[derive(Debug, Clone, Copy)]
pub struct Thresholds {
    pub temp_c: f64,
    pub vram_pct: f64,
    pub sustain_secs: u64,
    pub rearm_secs: u64,
}

impl Default for Thresholds {
    fn default() -> Self {
        Self { temp_c: 85.0, vram_pct: 95.0, sustain_secs: 20, rearm_secs: 60 }
    }
}

/// One reading: the running job (id, name) and the GPU's temperature and memory.
#[derive(Debug, Clone, Default)]
pub struct Sample {
    pub job: Option<(String, String)>,
    pub temp_c: Option<f64>,
    pub vram_used_mb: Option<f64>,
    pub vram_total_mb: Option<f64>,
}

impl Sample {
    /// From the PC helper's `/status` and `/gpu` answers (first GPU, first running job).
    pub fn from_pc(status: Option<&Value>, gpu: Option<&Value>) -> Self {
        let job = status.and_then(|s| s["running"].as_array()).and_then(|r| r.first()).map(|j| {
            (j["id"].as_str().unwrap_or_default().to_string(), j["name"].as_str().unwrap_or("a job").to_string())
        });
        let g = gpu.and_then(|g| g["gpus"].get(0));
        Self {
            job,
            temp_c: g.and_then(|g| g["temperature_c"].as_f64()),
            vram_used_mb: g.and_then(|g| g["vram_used_mb"].as_f64()),
            vram_total_mb: g.and_then(|g| g["vram_total_mb"].as_f64()),
        }
    }

    fn value(&self, kind: Kind) -> Option<f64> {
        match kind {
            Kind::Temp => self.temp_c,
            Kind::Vram => match (self.vram_used_mb, self.vram_total_mb) {
                (Some(u), Some(t)) if t > 0.0 => Some(u / t * 100.0),
                _ => None,
            },
        }
    }
}

/// A condition holding right now (for the amber notice on Status).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Active {
    pub kind: Kind,
    pub value: f64,
    pub job_name: String,
    pub since: u64,
}

/// A macOS notification to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Alert {
    pub kind: Kind,
    pub title: String,
    pub body: String,
}

#[derive(Debug, Default)]
struct Cond {
    above_since: Option<u64>,
    clear_since: Option<u64>,
    disarmed: bool,
    value: f64,
    /// Jobs this condition already notified about (newest last, capped).
    notified: VecDeque<String>,
}

const MAX_JOBS_REMEMBERED: usize = 16;

#[derive(Debug, Default)]
pub struct Watch {
    temp: Cond,
    vram: Cond,
    job_name: String,
}

/// A job's name shortened for a notification: "ffmpeg -i a.mov …".
pub fn short_job(name: &str) -> String {
    let n: String = name.chars().take(40).collect();
    if name.chars().count() > 40 {
        format!("{} …", n.trim_end())
    } else {
        n
    }
}

fn alert(kind: Kind, value: f64, job: &str) -> Alert {
    let job = short_job(job);
    match kind {
        Kind::Temp => Alert {
            kind,
            title: "PC graphics card is very hot".into(),
            body: format!("PC GPU is at {value:.0} °C during ‘{job}’ — it may slow down or stop"),
        },
        Kind::Vram => Alert {
            kind,
            title: "PC graphics memory is almost full".into(),
            body: format!("PC GPU memory is {value:.0}% full during ‘{job}’ — it may slow down or stop"),
        },
    }
}

impl Watch {
    fn cond(&mut self, kind: Kind) -> &mut Cond {
        match kind {
            Kind::Temp => &mut self.temp,
            Kind::Vram => &mut self.vram,
        }
    }

    /// Take one reading at `now` (Unix seconds). Returns the notifications to send now.
    pub fn observe(&mut self, now: u64, s: &Sample, t: &Thresholds) -> Vec<Alert> {
        let mut out = vec![];
        if let Some((_, name)) = &s.job {
            self.job_name = name.clone();
        }
        for kind in [Kind::Temp, Kind::Vram] {
            let limit = if kind == Kind::Temp { t.temp_c } else { t.vram_pct };
            let value = s.value(kind);
            let job = s.job.clone();
            let c = self.cond(kind);
            // Only during a job; no reading counts as clear.
            let over = match (&job, value) {
                (Some(_), Some(v)) if v >= limit => Some(v),
                _ => None,
            };
            match over {
                Some(v) => {
                    c.value = v;
                    c.clear_since = None;
                    let since = *c.above_since.get_or_insert(now);
                    let (id, name) = job.expect("over needs a job");
                    if now.saturating_sub(since) >= t.sustain_secs && !c.disarmed && !c.notified.contains(&id) {
                        c.disarmed = true;
                        c.notified.push_back(id);
                        while c.notified.len() > MAX_JOBS_REMEMBERED {
                            c.notified.pop_front();
                        }
                        out.push(alert(kind, v, &name));
                    }
                }
                None => {
                    c.above_since = None;
                    let since = *c.clear_since.get_or_insert(now);
                    if now.saturating_sub(since) >= t.rearm_secs {
                        c.disarmed = false;
                    }
                }
            }
        }
        out
    }

    /// Conditions that have held long enough to warn about, right now.
    pub fn active(&self, now: u64, t: &Thresholds) -> Vec<Active> {
        [(Kind::Temp, &self.temp), (Kind::Vram, &self.vram)]
            .into_iter()
            .filter_map(|(kind, c)| {
                let since = c.above_since?;
                (now.saturating_sub(since) >= t.sustain_secs).then(|| Active {
                    kind,
                    value: c.value,
                    job_name: self.job_name.clone(),
                    since,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn hot(job: &str, temp: f64) -> Sample {
        Sample {
            job: Some((job.into(), format!("ffmpeg {job}"))),
            temp_c: Some(temp),
            vram_used_mb: Some(1000.0),
            vram_total_mb: Some(24000.0),
        }
    }

    #[test]
    fn warns_once_after_20_seconds() {
        let t = Thresholds::default();
        let mut w = Watch::default();
        assert!(w.observe(0, &hot("a", 88.0), &t).is_empty());
        assert!(w.observe(10, &hot("a", 88.0), &t).is_empty());
        assert!(w.active(10, &t).is_empty());
        let a = w.observe(20, &hot("a", 88.0), &t);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].body, "PC GPU is at 88 °C during ‘ffmpeg a’ — it may slow down or stop");
        assert_eq!(w.active(20, &t)[0].kind, Kind::Temp);
        assert!(w.observe(30, &hot("a", 90.0), &t).is_empty());
    }

    #[test]
    fn a_short_spike_does_not_warn() {
        let t = Thresholds::default();
        let mut w = Watch::default();
        w.observe(0, &hot("a", 88.0), &t);
        w.observe(10, &hot("a", 70.0), &t);
        assert!(w.observe(25, &hot("a", 88.0), &t).is_empty());
        assert!(w.active(25, &t).is_empty());
    }

    #[test]
    fn only_during_jobs() {
        let t = Thresholds::default();
        let mut w = Watch::default();
        let idle = Sample { job: None, temp_c: Some(95.0), ..Default::default() };
        for now in [0, 30, 60] {
            assert!(w.observe(now, &idle, &t).is_empty());
        }
        assert!(w.active(60, &t).is_empty());
    }

    #[test]
    fn one_per_job_and_rearms_after_60s_clear() {
        let t = Thresholds::default();
        let mut w = Watch::default();
        w.observe(0, &hot("a", 88.0), &t);
        assert_eq!(w.observe(20, &hot("a", 88.0), &t).len(), 1);
        // Clears for 60 s, then hot again in the same job: still only one for job a.
        w.observe(30, &hot("a", 60.0), &t);
        w.observe(95, &hot("a", 60.0), &t);
        w.observe(100, &hot("a", 88.0), &t);
        assert!(w.observe(130, &hot("a", 88.0), &t).is_empty());
        // A new job while still hot but not re-armed: nothing.
        let mut w2 = Watch::default();
        w2.observe(0, &hot("a", 88.0), &t);
        w2.observe(20, &hot("a", 88.0), &t);
        w2.observe(30, &hot("b", 88.0), &t);
        assert!(w2.observe(60, &hot("b", 88.0), &t).is_empty());
        // Clear 30 s only: still not armed.
        w2.observe(70, &hot("b", 60.0), &t);
        w2.observe(100, &hot("c", 88.0), &t);
        assert!(w2.observe(125, &hot("c", 88.0), &t).is_empty());
        // Clear 60 s: armed again, the next job warns.
        w2.observe(130, &hot("c", 60.0), &t);
        w2.observe(190, &hot("c", 60.0), &t);
        w2.observe(200, &hot("d", 88.0), &t);
        assert_eq!(w2.observe(220, &hot("d", 88.0), &t).len(), 1);
    }

    #[test]
    fn vram_at_95_percent() {
        let t = Thresholds::default();
        let mut w = Watch::default();
        let full = Sample {
            job: Some(("j".into(), "python train.py".into())),
            temp_c: Some(60.0),
            vram_used_mb: Some(23500.0),
            vram_total_mb: Some(24000.0),
        };
        w.observe(0, &full, &t);
        let a = w.observe(20, &full, &t);
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].kind, Kind::Vram);
        assert!(a[0].body.starts_with("PC GPU memory is 98% full during ‘python train.py’"));
    }

    #[test]
    fn configurable_temperature() {
        let t = Thresholds { temp_c: 80.0, ..Default::default() };
        let mut w = Watch::default();
        w.observe(0, &hot("a", 82.0), &t);
        assert_eq!(w.observe(20, &hot("a", 82.0), &t).len(), 1);
    }

    #[test]
    fn sample_from_pc_answers() {
        let st = json!({"running": [{"id": "j1", "name": "ffmpeg -i in.mov out.mp4"}]});
        let gpu = json!({"gpus": [{"temperature_c": 86.0, "vram_used_mb": 100.0, "vram_total_mb": 200.0}]});
        let s = Sample::from_pc(Some(&st), Some(&gpu));
        assert_eq!(s.job, Some(("j1".into(), "ffmpeg -i in.mov out.mp4".into())));
        assert_eq!(s.temp_c, Some(86.0));
        assert_eq!(s.value(Kind::Vram), Some(50.0));
        assert!(Sample::from_pc(None, None).job.is_none());
        assert_eq!(short_job(&"x".repeat(50)), format!("{} …", "x".repeat(40)));
    }
}
