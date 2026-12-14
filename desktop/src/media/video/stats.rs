use serde_json::json;
use std::time::Instant;

pub(super) struct Paint {
    pub time: Instant,
    pub clock: Option<(Instant, u64)>,
    pub pts: u64,
    pub decoded: u64,
    pub upload: f64,
}

fn summary(values: &[f64]) -> serde_json::Value {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let at = |p: usize| sorted.get((sorted.len() * p).div_ceil(100).saturating_sub(1));
    json!({"p50":at(50),"p95":at(95),"max":sorted.last()})
}

pub(super) fn start() -> Option<async_channel::Sender<Paint>> {
    let path = std::env::var_os("TARCSWEB_MEDIA_STATS")?;
    let (send, receive) = async_channel::bounded::<Paint>(128);
    std::thread::spawn(move || {
        let (mut intervals, mut drift, mut upload) = (Vec::new(), Vec::new(), Vec::new());
        let mut last = None;
        let mut decoded = 0;
        let mut last_pts_us = 0;
        loop {
            let paint = receive.recv_blocking();
            if let Ok(ref frame) = paint {
                decoded = frame.decoded;
                last_pts_us = frame.pts / 1000;
                upload.push(frame.upload);
                if let Some((sample, position)) = frame.clock {
                    if let Some(previous) = last {
                        intervals.push(frame.time.duration_since(previous).as_secs_f64() * 1000.);
                    }
                    last = Some(frame.time);
                    let clock = position + frame.time.duration_since(sample).as_nanos() as u64;
                    drift.push(clock.abs_diff(frame.pts) as f64 / 1e6);
                } else {
                    last = None;
                }
                if upload.len() > 240 && !upload.len().is_multiple_of(24) {
                    continue;
                }
            }
            // Periodic snapshots also cover capture harnesses that terminate the process.
            let stats = json!({"backend":super::backend_name(),"frames_presented":super::frames_presented(),
                "last_pts_us":last_pts_us,"decoded":decoded,"presented":upload.len(),"dropped":decoded.saturating_sub(upload.len() as u64),
                "interval_ms":summary(&intervals),"audio_drift_ms":summary(&drift),"upload_ms":summary(&upload)});
            if std::fs::write(&path, stats.to_string()).is_err() || paint.is_err() {
                break;
            }
        }
    });
    Some(send)
}
