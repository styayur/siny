# Contributing

TinySTT is a small offline Windows utility. Contributions should preserve the
core promise:

**Hold → Speak → Release → Text.**

## Scope

The v0.1 boundary intentionally excludes VAD, streaming ASR, diarization,
speaker recognition, cloud services, plugins, history databases, translation,
LLM correction, and meeting-transcription features.

## Development

Use the [Siny workspace](../../README.md#build-and-verify) on Windows x64.
Run `scripts/prepare_native.py` and set `SHERPA_ONNX_LIB_DIR` as shown there.
Submit changes to Siny. The standalone TinySTT repository is archived.

```powershell
cargo fmt --all -- --check
cargo clippy --locked -p tinystt --all-targets --all-features -- -D warnings
cargo test --locked -p tinystt --all-features
cargo build --locked --release -p tinystt
```

The repository does not commit model weights. Unit tests must use fake
recognizers and must not require a model download.

## Pull requests

- Keep changes focused on the push-to-talk workflow.
- Add or update tests for audio conversion, state transitions, settings, and
  error handling.
- Do not add telemetry, hidden network calls, or automatic model downloads.
- Document new dependencies and licenses in `THIRD_PARTY_NOTICES.md`.
- Keep user-facing errors actionable.
