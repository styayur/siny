# Contributing

TinyTTS is a small Windows desktop utility. Keep changes aligned with its core promise: tiny, offline, local-first, and easy to run.

## Development environment

Use the [Siny workspace](../../README.md#build-and-verify) on Windows x64.
Run `scripts/prepare_native.py` and set `SHERPA_ONNX_LIB_DIR` as shown there.
Submit changes to Siny. The standalone TinyTTS repository is archived.

```powershell
cargo fmt --all -- --check
cargo clippy --locked -p tinytts --all-targets --all-features -- -D warnings
cargo test --locked -p tinytts --all-features
cargo build --locked --release -p tinytts
```

The mock tests (`cargo test --locked -p tinytts --no-default-features`) run without a model.
The GUI and native acceptance probe require the [reviewed Kokoro model](docs/model-provenance.md).

## Before opening a pull request

- Add regression tests for behaviour changes.
- Include a screenshot or short recording for UI changes.
- Document configuration or persistence compatibility changes.
- Do not commit models, downloaded archives, generated audio, logs, `target/`, or release bundles.
- New third-party models, libraries, fonts, or data require source URL, exact version, license, and redistribution terms.
- Keep the app local-first. Do not add analytics, accounts, cloud uploads, or implicit model downloads without an explicit product decision.

## Pull requests

Clear conventional-style titles are preferred (`fix: ...`, `feat: ...`, `docs: ...`) but not mandatory. Keep each PR focused. Maintainers perform releases; contributors should not create release tags or publish assets.

Security issues must follow [SECURITY.md](SECURITY.md), not the public issue tracker.
