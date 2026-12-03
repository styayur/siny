# SPDX-License-Identifier: AGPL-3.0-only
"""Measure the production native backend without clipboard or audio-device access."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import statistics
import subprocess
import sys
import time
import tomllib

import psutil

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / "work/native-latency"
PROGRAM = ROOT / "target/release/examples/native_latency.exe"


def run(mode, threads, fixture, prime, repeats, run_id):
    stem = f"{mode}-t{threads}-{fixture}-{prime}-{run_id}"
    report_path = OUT / (stem + ".toml")
    trace = OUT / (stem + ".trace")
    log_path = OUT / (stem + ".log")
    if any(path.exists() for path in (report_path, trace, log_path, OUT / (stem + ".json"))):
        raise FileExistsError(f"Evidence already exists for {stem}")
    environment = os.environ.copy()
    environment.setdefault("SINY_TEST_KOKORO", str(ROOT / ".test-model/kokoro-multi-lang-v1_0"))
    environment.setdefault("SINY_TEST_ASR", str(ROOT / ".test-model/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17"))
    environment["SINY_TIMING_OUTPUT"] = str(trace)
    samples = []
    connections = []
    command = [str(PROGRAM), mode, str(threads), fixture, prime, str(repeats), str(report_path)]
    source_sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
    source_diff = subprocess.check_output(["git", "diff", "--binary", "HEAD"], cwd=ROOT)
    probe_sha256 = hashlib.sha256((ROOT / "crates/siny/examples/native_latency.rs").read_bytes()).hexdigest()
    started = time.monotonic()
    with log_path.open("w", encoding="utf-8") as log:
        child = subprocess.Popen(
            command,
            cwd=ROOT, env=environment, stdout=log, stderr=log,
            creationflags=subprocess.CREATE_NO_WINDOW,
        )
        process = psutil.Process(child.pid)
        process.cpu_percent()
        psutil.cpu_percent()
        network_next = 0.0
        timeout = False
        while child.poll() is None:
            elapsed = time.monotonic() - started
            if elapsed > (300 if mode == "numbers" else 180):
                timeout = True
                child.terminate()
                break
            try:
                memory = process.memory_info()
                samples.append({
                    "elapsed_s": round(elapsed, 3),
                    "unix_ms": time.time_ns() // 1_000_000,
                    "rss_bytes": memory.rss,
                    "private_bytes": memory.private,
                    "cpu_percent_one_core": process.cpu_percent(),
                    "system_cpu_percent": psutil.cpu_percent(),
                })
                if elapsed >= network_next:
                    connection_sample = {"elapsed_s": round(elapsed, 3)}
                    try:
                        connection_sample["inet_connections"] = len(process.net_connections(kind="inet"))
                    except psutil.AccessDenied:
                        connection_sample["error"] = "AccessDenied"
                    connections.append(connection_sample)
                    network_next = elapsed + 1
            except psutil.NoSuchProcess:
                break
            time.sleep(0.25)
        returncode = child.wait(timeout=10)
    observation = {
        "stem": stem,
        "mode": mode,
        "threads": threads,
        "fixture": fixture,
        "prime": prime,
        "requested_iterations": repeats,
        "timeout": timeout,
        "returncode": returncode,
        "wall_s": time.monotonic() - started,
        "source_sha": source_sha,
        "tracked_diff_sha256": hashlib.sha256(source_diff).hexdigest(),
        "probe_sha256": probe_sha256,
        "binary_sha256": hashlib.sha256(PROGRAM.read_bytes()).hexdigest(),
        "runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "command": command,
        "network_observation": "Sampled process TCP/UDP sockets; host networking remains enabled",
        "connections": connections,
        "samples": samples,
    }
    if report_path.exists():
        try:
            observation["report"] = tomllib.loads(report_path.read_text(encoding="utf-8"))
        except tomllib.TOMLDecodeError as error:
            observation["report_parse_error"] = str(error)
    if "report" in observation:
        observation["idle"] = []
        for window in observation["report"].get("idle_windows", []):
            idle_samples = [
                sample for sample in samples
                if window["start_unix_ms"] + 500 <= sample["unix_ms"] <= window["end_unix_ms"] - 100
            ]
            if idle_samples:
                observation["idle"].append({
                    **window,
                    "n": len(idle_samples),
                    "rss_median_mib": statistics.median(row["rss_bytes"] for row in idle_samples) / 2**20,
                    "private_median_mib": statistics.median(row["private_bytes"] for row in idle_samples) / 2**20,
                    "cpu_mean_one_core_percent": statistics.mean(row["cpu_percent_one_core"] for row in idle_samples),
                    "host_cpu_mean_percent": statistics.mean(row["system_cpu_percent"] for row in idle_samples),
                })
    events = []
    if trace.exists():
        for line_number, line in enumerate(trace.read_text(encoding="utf-8").splitlines(), start=1):
            fields = line.split()
            if len(fields) != 3 or not all(value.isdecimal() for value in fields[1:]):
                observation.setdefault("invalid_trace_lines", []).append(line_number)
                continue
            stage, elapsed, unix = fields
            events.append({"stage": stage, "elapsed_us": int(elapsed), "unix_ns": int(unix)})
    stages = []
    current = {}
    for event in events:
        if event["stage"] == "model-start":
            current = {"start": event["elapsed_us"]}
        elif event["stage"] == "model-ready" and "start" in current:
            current["model_ms"] = (event["elapsed_us"] - current["start"]) / 1000
            current["ready"] = event["elapsed_us"]
        elif event["stage"] == "language-and-text-ready" and "ready" in current:
            current["text_ms"] = (event["elapsed_us"] - current["ready"]) / 1000
        elif event["stage"] == "first-audio" and "model_ms" in current:
            current["first_audio_ms"] = (event["elapsed_us"] - current["start"]) / 1000
            stages.append(current)
    observation["stages"] = stages
    if mode == "cancel" and observation.get("report", {}).get("cancel_unix_ms"):
        cancelled_at = observation["report"]["cancel_unix_ms"] * 1_000_000
        observation["backend_ready_before_cancel"] = any(
            event["stage"] == "language-and-text-ready" and event["unix_ns"] < cancelled_at
            for event in events[:3]
        )
    (OUT / (stem + ".json")).write_text(json.dumps(observation, indent=2), encoding="utf-8")
    print(json.dumps({
        "stem": stem, "returncode": returncode, "timeout": timeout,
        "wall_s": round(observation["wall_s"], 2),
        "first_audio_ms": [round(row["first_audio_ms"], 2) for row in observation.get("report", {}).get("observations", [])],
        "failure": observation.get("report", {}).get("failure"),
    }), flush=True)
    return observation


def distribution(values):
    return {
        "n": len(values),
        "p50_ms": statistics.median(values),
        "p95_ms": sorted(values)[math.ceil(len(values) * .95) - 1],
        "min_ms": min(values),
        "max_ms": max(values),
    }


def summarize():
    data = []
    for path in OUT.glob("benchmark-t*.json"):
        if path.stem.endswith("-smoke"):
            continue
        data.append(json.loads(path.read_text(encoding="utf-8")))
    groups = {}
    for row in data:
        key = (
            f"threads={row['threads']},fixture={row['fixture']},prime={row['prime']},"
            f"binary={row['binary_sha256']}"
        )
        group = groups.setdefault(key, {
            "runs": 0, "process_timeouts": 0, "failed_processes": 0, "files": [],
            "first": [], "warm": [], "prime": [], "over_20s": 0,
            "model_prime": [], "model_first": [], "model_reuse": [], "idle": {},
            "requested_iterations": 0, "completed_iterations": 0,
            "incomplete_processes": 0,
        })
        group["runs"] += 1
        group["files"].append(row["stem"] + ".json")
        group["process_timeouts"] += row["timeout"]
        group["failed_processes"] += row["returncode"] != 0
        group["requested_iterations"] += row.get("requested_iterations", int(row["command"][-2]))
        report = row.get("report", {})
        completed = len(report.get("observations", []))
        group["completed_iterations"] += completed
        requested = row.get("requested_iterations", int(row["command"][-2]))
        group["incomplete_processes"] += completed != requested
        if "prime_ms" in report:
            group["prime"].append(report["prime_ms"])
        for sample in report.get("observations", []):
            group["first" if sample["iteration"] == 0 else "warm"].append(sample["first_audio_ms"])
            group["over_20s"] += sample["first_audio_ms"] > 20000
        stages = row.get("stages", [])
        if row["prime"] == "synthesis" and stages:
            group["model_prime"].append(stages[0]["model_ms"])
            stages = stages[1:]
        for index, stage in enumerate(stages):
            group["model_first" if index == 0 else "model_reuse"].append(stage["model_ms"])
        for idle in row.get("idle", []):
            group["idle"].setdefault(idle["phase"], []).append(idle)
    for group in groups.values():
        for key in ("first", "warm", "prime", "model_prime", "model_first", "model_reuse"):
            if group[key]:
                group[key] = distribution(group[key])
        for phase, rows in group["idle"].items():
            group["idle"][phase] = {
                "n_runs": len(rows),
                "rss_median_mib": statistics.median(row["rss_median_mib"] for row in rows),
                "private_median_mib": statistics.median(row["private_median_mib"] for row in rows),
                "cpu_mean_one_core_percent": statistics.mean(row["cpu_mean_one_core_percent"] for row in rows),
                "host_cpu_mean_percent": statistics.mean(row["host_cpu_mean_percent"] for row in rows),
            }
    result = {
        "summary_source_sha": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "observed_source_sha": sorted({row["source_sha"] for row in data}),
        "observed_probe_sha256": sorted({row["probe_sha256"] for row in data}),
        "summary_runner_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
        "observed_runner_sha256": sorted({row["runner_sha256"] for row in data}),
        "observed_tracked_diff_sha256": sorted({row["tracked_diff_sha256"] for row in data}),
        "binary_sha256": hashlib.sha256(PROGRAM.read_bytes()).hexdigest(),
        "observed_binary_sha256": sorted({row["binary_sha256"] for row in data}),
        "host": {
            "logical_cpus": psutil.cpu_count(),
            "physical_cpus": psutil.cpu_count(logical=False),
            "ram_bytes": psutil.virtual_memory().total,
            "python": sys.version,
        },
        "metric": "production backend first generated chunk, without audio device or playback",
        "quantile": "nearest-rank p95, median p50; first is a fresh process with filesystem caches uncontrolled",
        "groups": groups,
    }
    (OUT / "native-summary.json").write_text(json.dumps(result, indent=2), encoding="utf-8")
    print(json.dumps(result, indent=2))


def succeeded(observation):
    report = observation.get("report", {})
    complete = False
    if observation["mode"] == "benchmark":
        complete = len(report.get("observations", [])) == observation["requested_iterations"]
    elif observation["mode"] == "numbers":
        numbers = report.get("numbers", [])
        complete = len(numbers) == 14 and all(row["normalization_matches"] for row in numbers)
    elif observation["mode"] == "cancel":
        complete = report.get("cancelled") is True and report.get("recovery_ms", 0) > 0
    return (
        not observation["timeout"]
        and observation["returncode"] == 0
        and bool(report)
        and not report.get("failure")
        and complete
    )


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("stage", choices=("smoke", "matrix", "controlled", "numbers", "cancel", "summary"))
parser.add_argument("--tag", default="")
parser.add_argument("--output", type=Path, default=OUT)
parser.add_argument("--program", type=Path, default=PROGRAM)
args = parser.parse_args()
OUT = args.output.resolve()
PROGRAM = args.program.resolve()
OUT.mkdir(parents=True, exist_ok=True)
if Path(args.tag).name != args.tag and args.tag:
    parser.error("--tag must be a filename component")
results = []
if args.stage == "smoke":
    results.append(run("benchmark", 2, "english_short", "none", 3, args.tag + "smoke"))
elif args.stage == "controlled":
    # Rotate configurations between blocks to reduce ordering and cache bias.
    # Host coordination and telemetry are still required for a low-load claim.
    configurations = [(2, "none"), (1, "none"), (4, "none"), (2, "model"), (2, "synthesis")]
    for run_id in range(3):
        order = configurations[run_id:] + configurations[:run_id]
        for threads, prime in order:
            for fixture in ("english_short", "mixed_short"):
                results.append(run("benchmark", threads, fixture, prime, 5, args.tag + str(run_id)))
    summarize()
elif args.stage == "matrix":
    for run_id in range(3):
        for threads in (2, 1, 4):
            for fixture in ("english_short", "mixed_short"):
                results.append(run("benchmark", threads, fixture, "none", 6, args.tag + str(run_id)))
    for prime in ("model", "synthesis"):
        for run_id in range(3):
            for fixture in ("english_short", "mixed_short"):
                results.append(run("benchmark", 2, fixture, prime, 4, args.tag + str(run_id)))
    for fixture in ("english_long", "mixed_long"):
        for run_id in range(3):
            results.append(run("benchmark", 2, fixture, "none", 3, args.tag + str(run_id)))
    summarize()
elif args.stage == "numbers":
    results.append(run("numbers", 2, "corpus", "none", 1, args.tag + "0"))
elif args.stage == "cancel":
    for run_id in range(3):
        results.append(run("cancel", 2, "english_long", "model", 1, args.tag + str(run_id)))
else:
    summarize()
if results and not all(succeeded(observation) for observation in results):
    raise SystemExit(1)
