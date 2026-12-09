//! Periodically writes the charts' market readings to a JSON file in the
//! data folder, so an external agent (the MCP bridge) can read them.

use crate::chart::kline::MarketReading;

use serde::Serialize;
use std::sync::Mutex;
use std::time::{Duration, Instant};

pub const FILE_NAME: &str = "market-reading.json";
const WRITE_INTERVAL: Duration = Duration::from_secs(3);

static LAST_WRITE: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Serialize)]
struct Snapshot<'a> {
    generated_at_ms: u64,
    charts: &'a [MarketReading],
}

/// Writes the readings at most every few seconds. `readings` is only called
/// when a write is due.
pub fn maybe_write(now: Instant, readings: impl FnOnce() -> Vec<MarketReading>) {
    {
        let Ok(mut last) = LAST_WRITE.lock() else {
            return;
        };
        if last.is_some_and(|last| now.duration_since(last) < WRITE_INTERVAL) {
            return;
        }
        *last = Some(now);
    }

    let readings = readings();
    let snapshot = Snapshot {
        generated_at_ms: exchange::UnixMs::now().as_u64(),
        charts: &readings,
    };
    let json = match serde_json::to_vec_pretty(&snapshot) {
        Ok(json) => json,
        Err(error) => {
            log::warn!("Market reading serialization failed: {error}");
            return;
        }
    };

    std::thread::spawn(move || {
        let path = data::data_path(Some(FILE_NAME));
        let tmp = path.with_extension("json.tmp");
        let result = std::fs::write(&tmp, &json).and_then(|()| std::fs::rename(&tmp, &path));
        if let Err(error) = result {
            log::warn!("Market reading write to {path:?} failed: {error}");
        }
    });
}
