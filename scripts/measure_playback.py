# SPDX-License-Identifier: AGPL-3.0-only
"""Measure Windows hotkey delivery to a calibrated WASAPI loopback endpoint."""
import argparse
from concurrent.futures import ThreadPoolExecutor
from contextlib import contextmanager
import ctypes
import hashlib
import importlib.metadata
import io
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import tempfile
import threading
import time
import uuid
import warnings
import wave
import winsound
import zipfile

import numpy as np
import psutil
import soundcard as sc
import win32api
import win32clipboard as clipboard
import win32con
import win32gui
import win32process

FIXTURES = {
    "english_short": "The delivery contains 12 blue boxes and 30 green cups.",
    "mixed_short": "今天有 12 个盒子。The delivery contains 30 green cups.",
    "english_long": "The delivery contains 12 blue boxes and 30 green cups. " * 7,
    "mixed_long": "今天有 12 个盒子。The delivery contains 30 green cups. " * 7,
}
user32 = ctypes.windll.user32
sequence = user32.GetClipboardSequenceNumber
HISTORY_FORMATS = {
    name: clipboard.RegisterClipboardFormat(name)
    for name in ("CanIncludeInClipboardHistory", "CanUploadToCloudClipboard", "ExcludeClipboardContentFromMonitorProcessing")
}

@contextmanager
def fixture_clipboard(text):
    # Hold the clipboard lock for copying and replacement. Only replace data
    # we can restore byte-for-byte using memory-backed clipboard formats.
    clipboard.OpenClipboard()
    try:
        original = []
        fmt = 0
        while fmt := clipboard.EnumClipboardFormats(fmt):
            data = clipboard.GetClipboardData(fmt)
            if not isinstance(data, (bytes, str)):
                raise RuntimeError("The existing clipboard format cannot be restored safely by this probe.")
            original.append((fmt, data))
        clipboard.EmptyClipboard()
        clipboard.SetClipboardText(text, win32con.CF_UNICODETEXT)
        for fmt in HISTORY_FORMATS.values():
            clipboard.SetClipboardData(fmt, b"\0" * 4)
    finally:
        clipboard.CloseClipboard()
    owned_sequence = sequence()
    try:
        yield
    finally:
        clipboard.OpenClipboard()
        try:
            if sequence() == owned_sequence:
                clipboard.EmptyClipboard()
                for fmt, data in original:
                    if isinstance(data, str) and fmt == win32con.CF_UNICODETEXT:
                        clipboard.SetClipboardText(data, fmt)
                    else:
                        clipboard.SetClipboardData(fmt, data)
        finally:
            clipboard.CloseClipboard()

def hotkey(on_trigger):
    win32api.keybd_event(win32con.VK_LCONTROL, 0x1d, 0, 0)
    win32api.keybd_event(win32con.VK_LMENU, 0x38, 0, 0)
    try:
        time.sleep(0.06)
        trigger = time.perf_counter(), time.time_ns()
        on_trigger(trigger)
        win32api.keybd_event(0x53, 0x1f, 0, 0)
        time.sleep(0.06)
        win32api.keybd_event(0x53, 0x1f, win32con.KEYEVENTF_KEYUP, 0)
    finally:
        for key, scan in ((win32con.VK_LMENU, 0x38), (win32con.VK_LCONTROL, 0x1d)):
            win32api.keybd_event(key, scan, win32con.KEYEVENTF_KEYUP, 0)
    return trigger

def focus_candidate(pid):
    windows = []
    def select(hwnd, _):
        if (win32gui.IsWindowVisible(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == pid
                and win32gui.GetWindowText(hwnd) == "Siny"):
            windows.append(hwnd)
        return True
    win32gui.EnumWindows(select, None)
    if len(windows) != 1:
        return False
    try:
        win32gui.SetForegroundWindow(windows[0])
    except Exception:
        pass
    return win32gui.GetForegroundWindow() == windows[0]

def hide_to_tray(pid):
    windows = []
    def select(hwnd, _):
        if (win32gui.IsWindowVisible(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == pid
                and win32gui.GetWindowText(hwnd) == "Siny"):
            windows.append(hwnd)
        return True
    win32gui.EnumWindows(select, None)
    if len(windows) != 1:
        raise RuntimeError("Siny window could not be identified for tray qualification.")
    hwnd = windows[0]
    win32gui.PostMessage(hwnd, win32con.WM_CLOSE, 0, 0)
    deadline = time.monotonic() + 8
    while win32gui.IsWindowVisible(hwnd) and time.monotonic() < deadline:
        time.sleep(.1)
    if not win32gui.IsWindow(hwnd) or win32gui.IsWindowVisible(hwnd):
        raise RuntimeError("Siny did not retain a hidden tray window.")

def rms(samples):
    return float(np.sqrt(np.mean(samples ** 2)))

def calibrate(device):
    source = io.BytesIO()
    with wave.open(source, "wb") as wav:
        wav.setparams((1, 2, 48000, 0, "NONE", "not compressed"))
        signal = np.sin(np.arange(48000) * (2 * np.pi * 440 / 48000)) * 1100
        wav.writeframes(signal.astype("<i2").tobytes())
    with device.recorder(samplerate=48000, blocksize=960) as recorder:
        baseline = max(rms(recorder.record(numframes=960)) for _ in range(15))
        if baseline > .001:
            raise RuntimeError("Endpoint calibration requires a quiet output.")
        player = threading.Thread(target=winsound.PlaySound, args=(source.getvalue(), winsound.SND_MEMORY))
        player.start()
        try:
            peak = max(rms(recorder.record(numframes=960)) for _ in range(75))
        finally:
            player.join()
    result = {"baselineRms": baseline, "tonePeakRms": peak, "passed": peak > max(.002, baseline * 8)}
    if not result["passed"]:
        raise RuntimeError(f"Endpoint calibration failed: {result}")
    return result

def playback_onset(recorder, text, observation, state, capture=None):
    # 20 ms blocks. Store only time and signal level; discard audio samples.
    baseline = max(rms(recorder.record(numframes=960)) for _ in range(15))
    if baseline > 0.001:
        raise RuntimeError("Playback endpoint is not quiet enough for a reliable onset measurement.")
    observation[state + "BaselineRms"] = baseline
    observation[state + "ThresholdRms"] = max(.002, baseline * 8)
    with fixture_clipboard(text), ThreadPoolExecutor(max_workers=1) as executor:
        # Drain loopback while the key press/release delays run. Blocking this
        # reader for the hotkey's 120 ms can overrun a 20 ms capture buffer.
        trigger = []
        dispatched = executor.submit(hotkey, trigger.append)
        submitted = time.perf_counter()
        consecutive = 0
        onset = None
        observation[state + "PeakRms"] = 0.0
        observation[state + "BlocksObserved"] = 0
        observation[state + "MaxConsecutiveAboveThreshold"] = 0
        while time.perf_counter() - (trigger[0][0] if trigger else submitted) < 60:
            samples = recorder.record(numframes=960)
            if dispatched.done():
                dispatched.result()
            if not trigger:
                continue
            started, trigger_ns = trigger[0]
            observation[state + "TriggerUnixNs"] = trigger_ns
            signal = rms(samples)
            observation[state + "PeakRms"] = max(observation[state + "PeakRms"], signal)
            observation[state + "BlocksObserved"] += 1
            if signal >= max(0.002, baseline * 8):
                if not consecutive:
                    onset = (time.perf_counter() - started) * 1000
                    if capture is not None:
                        capture.clear()
                if capture is not None:
                    capture.append(samples.mean(axis=1))
                consecutive += 1
                observation[state + "MaxConsecutiveAboveThreshold"] = max(
                    observation[state + "MaxConsecutiveAboveThreshold"], consecutive)
                if consecutive >= 3:
                    if capture is not None:
                        silence = 0
                        for _ in range(550):
                            block = recorder.record(numframes=960)
                            capture.append(block.mean(axis=1))
                            silence = silence + 1 if rms(block) < 0.002 else 0
                            if silence >= 40:
                                break
                    return round(onset, 2)
            else:
                consecutive = 0
    observation[state + "TimedOut"] = True
    raise TimeoutError("No audio above the endpoint noise floor within 60 seconds of the hotkey.")

def idle(process):
    process.cpu_percent()
    psutil.cpu_percent()
    cpu = process.cpu_percent(interval=2)
    memory = process.memory_info()
    return {"cpuPercentOneCore": cpu, "rssBytes": memory.rss, "privateBytes": memory.private,
            "hostCpuPercent": psutil.cpu_percent()}

def recognize_fixture(program, samples, model, fixture, language):
    with tempfile.TemporaryDirectory(prefix="siny-synthetic-audio-") as temporary:
        path = Path(temporary) / "speech.wav"
        with wave.open(str(path), "wb") as signal:
            signal.setparams((1, 2, 48000, 0, "NONE", "not compressed"))
            samples = np.concatenate(samples).clip(-1, 1)
            signal.writeframes((samples * 32767).astype("<i2").tobytes())
        result = subprocess.run(
            [program, "--file", path, "--model-dir", model, "--language", language, "--num-threads", "2"],
            capture_output=True, encoding="utf-8", errors="replace", timeout=45,
        )
    text = result.stdout.lower()
    return {
        "returnCode": result.returncode,
        "twelve": any(token in text for token in ("12", "twelve", "十二")),
        "thirty": any(token in text for token in ("30", "thirty", "三十")),
        "englishWords": any(token in text for token in ("delivery", "boxes", "cups")),
        "chineseWords": any(token in text for token in ("今天", "盒子", "个盒")) if fixture.startswith("mixed") else None,
    }

def run(args, captured_warnings):
    if args.output.exists():
        raise FileExistsError("Use a fresh output filename to preserve existing evidence.")
    args.output.parent.mkdir(parents=True, exist_ok=True)
    if any(row.info["name"].lower() == "siny.exe" for row in psutil.process_iter(["name"]) if row.info["name"]):
        raise RuntimeError("A Siny process is already running.")
    with zipfile.ZipFile(args.archive) as source:
        entry = [name for name in source.namelist() if name.endswith("/siny.exe")]
        if len(entry) != 1:
            raise RuntimeError("Expected a single Siny executable in the candidate archive.")
        folder = Path(entry[0]).parent
        program = args.output.parent / ("playback-" + uuid.uuid4().hex[:12]) / folder.name / "siny.exe"
        program.parent.mkdir(parents=True, exist_ok=True)
        program.write_bytes(source.read(entry[0]))
    binary_hash = hashlib.sha256(program.read_bytes()).hexdigest()
    verification_path = args.verification or args.archive.parent / "verification.json"
    verification = None
    if verification_path.exists():
        verification = json.loads(verification_path.read_text(encoding="utf-8"))
        if verification["binary_sha256"] != binary_hash:
            raise RuntimeError("Candidate binary hash differs from the build verification record.")
    config = program.parent / "config"
    config.mkdir(exist_ok=True)
    model_path = args.kokoro.resolve().as_posix()
    (config / "siny.toml").write_text(
        f"kokoro_dir = {json.dumps(model_path)}\nthreads = {args.threads}\nvoice = {args.voice}\nclose_to_tray = true\nidle_unload_seconds = 60\n",
        encoding="utf-8",
    )
    speaker = sc.default_speaker()
    device = sc.get_microphone(id=speaker.id, include_loopback=True)
    observations = []
    report = {
        "source": args.source,
        "sourceClaim": "Caller-supplied PR head; applicationCommit records the candidate build revision",
        "applicationCommit": verification["application_commit"] if verification else None,
        "verificationSha256": hashlib.sha256(verification_path.read_bytes()).hexdigest() if verification else None,
        "visibility": args.visibility,
        "threads": args.threads,
        "voice": args.voice,
        "archiveSha256": hashlib.sha256(args.archive.read_bytes()).hexdigest(),
        "binarySha256": binary_hash,
        "runnerSha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "versions": {name: importlib.metadata.version(name) for name in ("numpy", "SoundCard", "psutil", "pywin32")},
        "endpointName": speaker.name,
        "endpointIdSha256": hashlib.sha256(speaker.id.encode()).hexdigest(),
        "probe": "Windows global hotkey dispatch to first above-threshold WASAPI loopback block receipt",
        "limits": [
            "20 ms blocks, three consecutive blocks required; scheduling and capture buffering add delay",
            "Endpoint loopback observes the rendered digital signal; acoustic speaker onset needs a physical reference",
            "Filesystem caches and shared host workload remain uncontrolled",
            "Synthetic audio is discarded after analysis; reverse ASR remains diagnostic",
        ],
        "requestedCases": args.repeats * len(args.fixtures),
        "requestedRequests": args.repeats * len(args.fixtures) * 2,
        "cases": observations,
        "conclusion": "incomplete",
    }
    try:
        report["calibration"] = calibrate(device)
        for _ in range(args.repeats):
            for fixture in args.fixtures:
                environment = os.environ.copy()
                trace = args.output.parent / f"siny-timing-{uuid.uuid4().hex}.log"
                environment["SINY_TIMING_OUTPUT"] = str(trace.resolve())
                playback_trace = trace.with_suffix(".playback.log")
                environment["SINY_PLAYBACK_OUTPUT"] = str(playback_trace.resolve())
                process = subprocess.Popen([program], cwd=program.parent, env=environment,
                                           creationflags=subprocess.CREATE_NO_WINDOW)
                try:
                    deadline = time.monotonic() + 20
                    while process.poll() is None and time.monotonic() < deadline:
                        if focus_candidate(process.pid):
                            break
                        time.sleep(.2)
                    else:
                        raise RuntimeError("Siny did not expose a focusable window before the deadline.")
                    if args.visibility == "tray":
                        hide_to_tray(process.pid)
                    row = {"fixture": fixture, "pid": process.pid,
                           "candidateForeground": args.visibility == "foreground",
                           "trayHidden": args.visibility == "tray",
                           "coldIdle": idle(psutil.Process(process.pid)), "trace": trace.name,
                           "playbackTrace": playback_trace.name}
                    report["latestAttempt"] = row
                    observations.append(row)
                    with device.recorder(samplerate=48000, blocksize=960) as recorder:
                        row["coldMs"] = playback_onset(recorder, FIXTURES[fixture], row, "cold")
                    # Allow the full fixture to finish but stay inside the idle unload window.
                    time.sleep(33 if fixture.endswith("long") else 6)
                    row["warmIdle"] = idle(psutil.Process(process.pid))
                    captured = [] if args.asr and fixture.endswith("short") else None
                    with device.recorder(samplerate=48000, blocksize=960) as recorder:
                        row["warmMs"] = playback_onset(recorder, FIXTURES[fixture], row, "warm", captured)
                    if captured:
                        row["offlineAsrObservation"] = recognize_fixture(program, captured, args.asr, fixture, args.asr_language)
                    print(json.dumps({key: value for key, value in row.items() if key != "offlineAsrObservation"}), flush=True)
                finally:
                    # Only our isolated candidate is owned by this probe.
                    if process.poll() is None:
                        process.terminate()
                        process.wait(timeout=8)
        report["conclusion"] = "completed"
    except Exception as error:
        report["error"] = str(error)
        raise
    finally:
        for row in observations:
            events = []
            playback_trace = args.output.parent / row["playbackTrace"]
            row["playbackDiagnostics"] = (
                playback_trace.read_text(encoding="utf-8").splitlines()
                if playback_trace.exists() else [])
            trace = args.output.parent / row["trace"]
            if trace.exists():
                for line_number, line in enumerate(trace.read_text(encoding="utf-8").splitlines(), start=1):
                    fields = line.split()
                    if len(fields) != 3 or not all(value.isdecimal() for value in fields[1:]):
                        row.setdefault("invalidTraceLines", []).append(line_number)
                        continue
                    stage, elapsed, unix = fields
                    events.append((stage, int(unix)))
            row["stages"] = {}
            for state in ("cold", "warm"):
                if state + "TriggerUnixNs" not in row:
                    continue
                trigger = row[state + "TriggerUnixNs"]
                end = row.get("warmTriggerUnixNs", 2**63) if state == "cold" else 2**63
                row["stages"][state] = {
                    stage: (unix - trigger) / 1e6
                    for stage, unix in events if trigger <= unix < end
                }
        report["completedCases"] = sum("coldMs" in row and "warmMs" in row for row in observations)
        report["completedRequests"] = sum(
            state + "Ms" in row for row in observations for state in ("cold", "warm")
        )
        report["requestTimeouts"] = sum(
            row.get(state + "TimedOut", False) for row in observations for state in ("cold", "warm")
        )
        report["requestsOver20Seconds"] = sum(
            row.get(state, 0) > 20000 for row in observations for state in ("coldMs", "warmMs")
        )
        report["aggregatesByFixture"] = {
            fixture: {
                state: {"n": len(data), "p50Ms": statistics.median(data),
                        "p95Ms": sorted(data)[math.ceil(0.95 * len(data)) - 1]}
                for state in ("coldMs", "warmMs")
                if (data := [row[state] for row in observations if row["fixture"] == fixture and state in row])
            }
            for fixture in args.fixtures
        }
        report["captureWarnings"] = [
            {"category": warning.category.__name__, "message": str(warning.message)}
            for warning in captured_warnings
        ]
        report["uninterruptedCapture"] = not any(
            "discontinuity" in str(warning.message).lower() for warning in captured_warnings
        )
        args.output.write_text(json.dumps(report, indent=2), encoding="utf-8")

if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--archive", type=Path, required=True)
    parser.add_argument("--kokoro", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--verification", type=Path)
    parser.add_argument("--repeats", type=int, default=3)
    parser.add_argument("--threads", type=int, choices=(1, 2, 4), default=2)
    parser.add_argument("--voice", type=int, default=3)
    parser.add_argument("--visibility", choices=("foreground", "tray"), default="foreground")
    parser.add_argument("--asr", type=Path)
    parser.add_argument("--asr-language", default="auto", choices=("auto", "zh", "en"))
    parser.add_argument("--fixtures", nargs="+", choices=FIXTURES, default=list(FIXTURES))
    with warnings.catch_warnings(record=True) as captured:
        warnings.simplefilter("always")
        run(parser.parse_args(), captured)
