// SPDX-License-Identifier: AGPL-3.0-only
//! Opt-in native measurements with synthetic text and in-memory audio.
//! This probe never opens an audio device or accesses the clipboard.
use serde::Serialize;
use sherpa_onnx::{OfflineRecognizer, OfflineRecognizerConfig, OfflineSenseVoiceModelConfig};
use siny::backend::SherpaBackend;
use siny_core::{Backend, Cancel, Operation, Scheduler, Settings};
use std::{
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

#[derive(Default, Serialize)]
struct Report {
    mode: String,
    threads: u8,
    fixture: String,
    prime: String,
    prime_ms: f64,
    idle_windows: Vec<IdleWindow>,
    observations: Vec<Observation>,
    numbers: Vec<NumberObservation>,
    cancelled: bool,
    cancel_unix_ms: u64,
    cancel_return_ms: f64,
    recovery_ms: f64,
    unloaded: bool,
    network_denied: bool,
    network_probe_blocked: bool,
    network_error_kind: Option<String>,
    network_error_code: Option<i32>,
    failure: Option<String>,
}

#[derive(Serialize)]
struct IdleWindow {
    phase: String,
    start_unix_ms: u64,
    end_unix_ms: u64,
    asr_loaded: bool,
    tts_loaded: bool,
}

#[derive(Serialize)]
struct Observation {
    iteration: usize,
    first_audio_ms: f64,
    total_ms: f64,
    frames: usize,
    chunks: usize,
    sample_rate: u32,
}

#[derive(Serialize)]
struct NumberObservation {
    name: String,
    voice: i32,
    input: String,
    expected: String,
    prepared: String,
    normalization_matches: bool,
    recognized: String,
    recognized_without_itn: String,
    frames: usize,
    sample_rate: u32,
}

fn fixture(name: &str) -> Result<String, String> {
    let english = "The delivery contains 12 blue boxes and 30 green cups.";
    let mixed = "今天有 12 个盒子。The delivery contains 30 green cups.";
    match name {
        "english_short" => Ok(english.into()),
        "mixed_short" => Ok(mixed.into()),
        "english_long" => Ok(format!("{english} ").repeat(7)),
        "mixed_long" => Ok(format!("{mixed} ").repeat(7)),
        _ => Err("Unknown fixture".into()),
    }
}

fn settings(threads: u8) -> Result<Settings, Box<dyn std::error::Error>> {
    Ok(Settings {
        kokoro_dir: std::env::var("SINY_TEST_KOKORO")?,
        sensevoice_dir: std::env::var("SINY_TEST_ASR")?,
        threads,
        ..Settings::default()
    })
}

fn measure(
    backend: &mut SherpaBackend,
    text: &str,
    iteration: usize,
) -> Result<Observation, String> {
    let started = Instant::now();
    let mut observation = Observation {
        iteration,
        first_audio_ms: 0.0,
        total_ms: 0.0,
        frames: 0,
        chunks: 0,
        sample_rate: 0,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    backend.synthesize_stream(text, &cancel, &mut |audio| {
        audio.validate(120)?;
        if observation.chunks == 0 {
            observation.first_audio_ms = started.elapsed().as_secs_f64() * 1000.0;
        }
        observation.frames += audio.samples.len();
        observation.chunks += 1;
        observation.sample_rate = audio.sample_rate;
        Ok(())
    })?;
    observation.total_ms = started.elapsed().as_secs_f64() * 1000.0;
    if observation.frames == 0 {
        return Err("No generated audio".into());
    }
    Ok(observation)
}

fn save(path: &std::path::Path, report: &Report) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::write(path, toml::to_string_pretty(report)?)?;
    Ok(())
}

fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("Clock must be after 1970")
        .as_millis() as u64
}

fn idle(backend: &SherpaBackend, report: &mut Report, phase: &str) {
    eprintln!("SINY_BENCH {phase}");
    let start_unix_ms = unix_ms();
    std::thread::sleep(Duration::from_secs(3));
    let (asr_loaded, tts_loaded) = backend.loaded();
    report.idle_windows.push(IdleWindow {
        phase: phase.into(),
        start_unix_ms,
        end_unix_ms: unix_ms(),
        asr_loaded,
        tts_loaded,
    });
}

fn benchmark(
    output: &std::path::Path,
    report: &mut Report,
    repeats: usize,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut backend = SherpaBackend::new(".", settings(report.threads)?)?;
    let text = fixture(&report.fixture)?;
    idle(&backend, report, "cold-idle");
    let started = Instant::now();
    match report.prime.as_str() {
        "none" => (),
        "model" => {
            backend.voices()?;
        }
        "synthesis" => {
            measure(&mut backend, "Ready.", 0)?;
        }
        _ => return Err("Prime must be none, model or synthesis".into()),
    }
    report.prime_ms = started.elapsed().as_secs_f64() * 1000.0;
    if report.prime != "none" {
        idle(&backend, report, "primed-idle");
    }
    for iteration in 0..repeats {
        eprintln!("SINY_BENCH iteration {iteration}");
        report
            .observations
            .push(measure(&mut backend, &text, iteration)?);
        save(output, report)?;
    }
    idle(&backend, report, "warm-idle");
    backend.unload();
    report.unloaded = backend.loaded() == (false, false);
    idle(&backend, report, "unloaded-idle");
    Ok(())
}

fn cancellation(report: &mut Report) -> Result<(), Box<dyn std::error::Error>> {
    let configuration = settings(report.threads)?;
    let backend = SherpaBackend::new(".", configuration.clone())?;
    let scheduler = Scheduler::new(backend, configuration)?;
    let preload = scheduler.submit(Operation::Voices)?;
    preload.result.recv_timeout(Duration::from_secs(60))??;
    let mut job = scheduler.submit(Operation::ReadStream(fixture("english_long")?))?;
    let receiver = job.audio.take().ok_or("Missing stream")?;
    std::thread::sleep(Duration::from_millis(20));
    let started = Instant::now();
    report.cancel_unix_ms = unix_ms();
    job.cancel();
    let result = job.result.recv_timeout(Duration::from_secs(60))?;
    report.cancel_return_ms = started.elapsed().as_secs_f64() * 1000.0;
    report.cancelled = result.as_ref().is_err_and(|error| error == "Cancelled");
    if !report.cancelled || receiver.try_recv().is_ok() {
        return Err("Cancelled inference exposed successful audio or completion".into());
    }
    let started = Instant::now();
    let recovered = scheduler.submit(Operation::Read("The delivery contains 12 boxes.".into()))?;
    recovered
        .result
        .recv_timeout(Duration::from_secs(60))??
        .audio
        .ok_or("Recovery did not generate audio")?
        .validate(120)?;
    report.recovery_ms = started.elapsed().as_secs_f64() * 1000.0;
    Ok(())
}

fn numbers(
    output: &std::path::Path,
    report: &mut Report,
) -> Result<(), Box<dyn std::error::Error>> {
    let fixtures = [
        (
            "integers",
            "I have 12 boxes and 30 cups.",
            "I have twelve boxes and thirty cups.",
            3,
        ),
        (
            "decimal",
            "The value is 3.14.",
            "The value is three point one four.",
            3,
        ),
        (
            "negative",
            "The value is -12.",
            "The value is minus twelve.",
            3,
        ),
        (
            "date",
            "Meet on 2024-01-02.",
            "Meet on January second, twenty twenty-four.",
            3,
        ),
        (
            "year",
            "It happened in 1996.",
            "It happened in nineteen ninety-six.",
            3,
        ),
        ("percent", "A 50% increase.", "A fifty percent increase.", 3),
        ("distance", "Walk 5 km.", "Walk five kilometers.", 3),
        ("storage", "Use 10 MB.", "Use ten megabytes.", 3),
        (
            "temperature",
            "It is -3.5°C.",
            "It is minus three point five degrees Celsius.",
            3,
        ),
        (
            "chinese",
            "今天有12个盒子和30个杯子。",
            "今天有12个盒子和30个杯子。",
            45,
        ),
        (
            "adjacent",
            "I have 3 cats和5个苹果",
            "I have three cats和5个苹果",
            45,
        ),
        (
            "mixed",
            "今天有 12 个盒子。The delivery contains 30 green cups.",
            "今天有 12 个盒子。The delivery contains thirty green cups.",
            45,
        ),
        ("isolated-english", "3", "three", 3),
        ("isolated-chinese", "3", "3", 45),
    ];
    let paths = tinystt::paths::Paths::new(".").resolve_model(&tinystt::settings::Settings {
        model_dir: std::env::var("SINY_TEST_ASR")?,
        ..Default::default()
    })?;
    let mut recognition_config = OfflineRecognizerConfig::default();
    recognition_config.model_config.sense_voice = OfflineSenseVoiceModelConfig {
        model: Some(paths.model.display().to_string()),
        language: Some("auto".into()),
        use_itn: false,
    };
    recognition_config.model_config.tokens = Some(paths.tokens.display().to_string());
    recognition_config.model_config.provider = Some("cpu".into());
    recognition_config.model_config.num_threads = i32::from(report.threads);
    let literal_recognizer = OfflineRecognizer::create(&recognition_config)
        .ok_or("Could not initialize recognition without inverse text normalization")?;
    let cancel: Cancel = Arc::new(AtomicBool::new(false));
    for voice in [3, 45] {
        let mut configuration = settings(report.threads)?;
        configuration.voice = voice;
        let mut backend = SherpaBackend::new(".", configuration)?;
        for (name, text, expected, speaker) in fixtures {
            if speaker != voice {
                continue;
            }
            eprintln!("SINY_BENCH number {name}");
            let prepared = tinytts::number_reading::prepare(text, voice);
            let audio = backend.synthesize(text, &cancel)?;
            let recognized = backend.recognize(&audio, &cancel)?;
            let stream = literal_recognizer.create_stream();
            stream.accept_waveform(audio.sample_rate as i32, &audio.samples);
            literal_recognizer.decode(&stream);
            let recognized_without_itn = stream
                .get_result()
                .ok_or("Recognition without inverse text normalization returned no result")?
                .text;
            report.numbers.push(NumberObservation {
                name: name.into(),
                voice,
                input: text.into(),
                expected: expected.into(),
                normalization_matches: prepared == expected,
                prepared,
                recognized,
                recognized_without_itn,
                frames: audio.samples.len(),
                sample_rate: audio.sample_rate,
            });
            save(output, report)?;
        }
        idle(&backend, report, &format!("voice-{voice}-tts-and-asr-idle"));
    }
    if report
        .numbers
        .iter()
        .any(|case| !case.normalization_matches)
    {
        return Err("Number normalization differs from the fixed expectations".into());
    }
    Ok(())
}

fn offline(
    output: &std::path::Path,
    report: &mut Report,
) -> Result<(), Box<dyn std::error::Error>> {
    // The launcher supplies a live loopback listener and a network-isolated token.
    // The launcher also verifies zero capabilities and listener reachability
    // before and after this child. A timeout alone does not prove isolation.
    let port: u16 = std::env::var("SINY_OFFLINE_PROBE_PORT")?.parse()?;
    let address = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    match std::net::TcpStream::connect_timeout(&address, Duration::from_secs(2)) {
        Ok(_) => return Err("Offline probe unexpectedly reached the listener".into()),
        Err(error) => {
            report.network_error_code = error.raw_os_error();
            report.network_error_kind = Some(format!("{:?}", error.kind()));
            report.network_denied = error.kind() == std::io::ErrorKind::PermissionDenied;
            report.network_probe_blocked = matches!(
                error.kind(),
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::TimedOut
            );
            if !report.network_probe_blocked {
                return Err(format!("Unexpected network probe failure: {error}").into());
            }
        }
    }
    numbers(output, report)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().collect();
    if arguments.len() != 7 {
        return Err("Usage: native_latency MODE THREADS FIXTURE PRIME REPEATS OUTPUT.toml".into());
    }
    let mut report = Report {
        mode: arguments[1].clone(),
        threads: arguments[2].parse()?,
        fixture: arguments[3].clone(),
        prime: arguments[4].clone(),
        ..Report::default()
    };
    let output = PathBuf::from(&arguments[6]);
    let result = match report.mode.as_str() {
        "benchmark" => benchmark(&output, &mut report, arguments[5].parse()?),
        "numbers" => numbers(&output, &mut report),
        "offline" => offline(&output, &mut report),
        "cancel" => cancellation(&mut report),
        _ => Err("Mode must be benchmark, numbers, offline or cancel".into()),
    };
    report.failure = result.as_ref().err().map(ToString::to_string);
    save(&output, &report)?;
    result
}
