// SPDX-License-Identifier: AGPL-3.0-only
//! Opt-in local benchmark events. Record only stage names and timestamps.
use std::{
    fs::{File, OpenOptions},
    io::Write,
    sync::{Mutex, OnceLock},
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub(crate) fn mark(stage: &'static str) {
    static OUTPUT: OnceLock<Option<Mutex<(Instant, File)>>> = OnceLock::new();
    let output = OUTPUT.get_or_init(|| {
        let path = std::env::var_os("SINY_TIMING_OUTPUT")?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .ok()?;
        Some(Mutex::new((Instant::now(), file)))
    });
    if let Some(output) = output {
        if let Ok(mut output) = output.lock() {
            let elapsed_us = output.0.elapsed().as_micros();
            let unix_ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let _ = writeln!(output.1, "{stage} {elapsed_us} {unix_ns}");
        }
    }
}

/// Separate opt-in diagnostics preserve the timing file's three-field format.
/// Details contain device identity/configuration or an output error, never speech.
pub(crate) fn playback(event: &str, detail: &str) {
    static OUTPUT: OnceLock<Option<Mutex<File>>> = OnceLock::new();
    let output = OUTPUT.get_or_init(|| {
        let path = std::env::var_os("SINY_PLAYBACK_OUTPUT")?;
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .ok()
            .map(Mutex::new)
    });
    if let Some(output) = output {
        if let Ok(mut file) = output.lock() {
            let unix_ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            // Escape device names and backend messages to keep one event per line.
            let _ = writeln!(file, "{unix_ns} {event} {detail:?}");
        }
    }
}
