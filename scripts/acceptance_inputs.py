"""Bind acceptance to the exact tested inputs, without publishing model files or paths."""
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import subprocess
import tarfile

import prepare_model
import prepare_sensevoice

ROOT = Path(__file__).resolve().parents[1]


def digest(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def model_input(pin, directory, *, compare_members):
    directory = Path(directory)
    archive = directory.parent / (pin.NAME + ".tar.bz2")
    if directory.name != pin.NAME or archive.stat().st_size != pin.SIZE or digest(archive) != pin.SHA256:
        raise ValueError("Model archive identity mismatch")
    actual = {}
    for path in [directory, *directory.rglob("*")]:
        if path.is_symlink() or (hasattr(path, "is_junction") and path.is_junction()):
            raise ValueError("Model links are not accepted")
        if path.is_file():
            actual[path.relative_to(directory.parent).as_posix()] = digest(path)
    if not actual:
        raise ValueError("Empty model directory")
    if compare_members:
        expected = {}
        with tarfile.open(archive, "r|bz2") as stream:
            for member in stream:
                name = PurePosixPath(member.name).as_posix()
                if member.isdir():
                    continue
                if not member.isfile() or name in expected:
                    raise ValueError("Invalid model member")
                with stream.extractfile(member) as source:
                    expected[name] = hashlib.file_digest(source, "sha256").hexdigest()
        if expected != actual:
            raise ValueError("Extracted model differs from reviewed archive")
    encoded = json.dumps(actual, sort_keys=True, separators=(",", ":")).encode()
    return dict(archive_sha256=pin.SHA256, size=pin.SIZE, files=len(actual),
                tree_sha256=hashlib.sha256(encoded).hexdigest())


def snapshot(*, compare_members=False):
    release = ROOT / "target/release"
    suffix = ".exe" if os.name == "nt" else ""
    binaries = {name: digest(release / (name + suffix))
                for name in ["siny", "examples/acceptance", "examples/native_model_acceptance"]}
    libraries = {p.name: digest(p) for p in sorted(Path(os.environ["SHERPA_ONNX_LIB_DIR"]).glob("*.lib"))}
    if not libraries:
        raise ValueError("Missing native libraries")
    return {
        "commit": subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip(),
        "run_id": os.environ.get("GITHUB_RUN_ID", "local"),
        "run_attempt": os.environ.get("GITHUB_RUN_ATTEMPT", "local"),
        "lock_sha256": digest(ROOT / "Cargo.lock"),
        "binaries": binaries,
        "libraries": libraries,
        "kokoro": model_input(prepare_model, os.environ["TINY_TTS_TEST_MODEL"], compare_members=compare_members),
        "sensevoice": model_input(prepare_sensevoice, os.environ["SINY_TEST_ASR"], compare_members=compare_members),
    }


def verify(report):
    if report.get("inputs") != snapshot():
        raise ValueError("Acceptance inputs changed or receipt missing")
