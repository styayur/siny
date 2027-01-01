# TinyTTS

Offline text-to-speech for Windows using Rust, sherpa-onnx and Kokoro.

[简体中文](README.zh-CN.md) · [Architecture](docs/architecture.md) · [Issues](https://github.com/styayur/siny/issues)

TinyTTS is archived and has no standalone release. See [Siny](../../README.md) for current use and settings migration. The steps below build the legacy application from the Siny workspace.

![TinyTTS desktop window with its text input, voice and playback controls](docs/assets/tinytts.png)

## Features

Chinese, English and mixed-text reading; segmented long text; Speak / Pause / Resume / Stop; voice selection; speed 0.5–2.0; 16-bit PCM WAV export. `Ctrl+Alt+S` reads the Windows clipboard while the app is running. Settings live beside the executable. A bounded audio queue limits queued audio.

Inference is local, without an account, telemetry or HTTP server. Python/Node.js are not runtime requirements. Source builds and the initial manual model download require network access.

## Build and first run

On Windows x64, use MSVC 14.51 or newer, stable Rust for `x86_64-pc-windows-msvc` and Python 3.12. Follow the [workspace build requirements](../../README.md#build-and-verify). Prepare the pinned SDK before building TinyTTS.

```powershell
git clone https://github.com/styayur/siny.git
cd siny
rustc -vV
python scripts/prepare_native.py
$env:SHERPA_ONNX_LIB_DIR = (Resolve-Path '.native/siny-sherpa-1.13.8-ort-1.28.3-win-x64-static-MT/lib').Path
cargo build --locked --release -p tinytts
```

Confirm `rustc -vV` reports the MSVC host. The executable is `target/release/TinyTTS.exe`. Work in that directory for model setup:

```powershell
Set-Location ./target/release
```

Download the pinned model, verify its hash **before extraction**, and inspect its paths:

```powershell
New-Item -ItemType Directory -Force models | Out-Null
curl.exe -L -o kokoro.tar.bz2 https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/kokoro-multi-lang-v1_0.tar.bz2
$expected = '554078E536E7F426BE00F3BDA601307DBC26B3BAA3607AF962ABE61FE167C25C'
if ((Get-FileHash ./kokoro.tar.bz2 -Algorithm SHA256).Hash -ne $expected) { throw 'Model checksum mismatch' }
tar -tf ./kokoro.tar.bz2 | Select-Object -First 15
tar -xf ./kokoro.tar.bz2 -C ./models
```

The archive includes a model directory. Rename that extracted directory to `models/kokoro` without replacing an existing model, or set `model_dir` to its absolute path. Merely extracting beside the EXE does not establish the default layout. Preserve the complete model contents, including lexicons and dictionary data:

```text
TinyTTS.exe
models/kokoro/
  model.onnx
  voices.bin
  tokens.txt
  espeak-ng-data/
  lexicon-us-en.txt
  lexicon-zh.txt
  dict/
config/config.toml   # created when settings are saved
```

The model archive is 349,894,751 bytes and has separate component terms; see [provenance](docs/model-provenance.md) and [third-party notices](THIRD_PARTY_NOTICES.md). The app never downloads models at runtime. A missing-model error lists the path searched.

```powershell
.\TinyTTS.exe
```

Wait for `Loading model...` to become `Ready`, paste text and press Speak. Pause/Resume controls playback; Stop clears queued audio and cancels generation. Save WAV renders the full text to a mono PCM WAV. The global shortcut reads clipboard text, so check clipboard contents before using it.

## Configuration

Copy this component’s [config.example.toml](config.example.toml) to `config/config.toml` beside the EXE for manual configuration, or save voice/speed in the UI.

| Key | Default | Meaning |
| --- | --- | --- |
| `voice` | `af_heart` | A voice present in the selected model |
| `speed` | `1.0` | 0.5–2.0 playback speed |
| `num_threads` | `2` | 1, 2 or 4 inference threads; restart after changes |
| `model_dir` | Empty | Optional absolute override; otherwise `models/kokoro` beside the EXE |

## Testing and limits

From the Siny root, keep the SDK environment variable set and run the component checks.

```powershell
cargo fmt --all -- --check
cargo clippy --locked -p tinytts --all-targets --all-features -- -D warnings
cargo test --locked -p tinytts --all-features
```

Use `cargo test --locked -p tinytts --no-default-features` to skip the GUI, audio and native inference libraries. The Rust dependencies still apply. Mock tests cannot establish speech quality or device compatibility. [Siny Windows CI](../../.github/workflows/ci.yml) separately verifies the model and exercises native inference, cancellation, recovery and WAV output. It excludes models and audio from uploaded artifacts. See the [November 2026 native and GUI record](docs/native-security-and-gui.md). Windows is the supported target. Pronunciation and voice coverage depend on the model.

## Contributing and next work

[CONTRIBUTING.md](CONTRIBUTING.md) covers development and asset rules; use [Issues](https://github.com/styayur/siny/issues) for redacted reproductions and [SECURITY.md](SECURITY.md) for vulnerabilities. Do not commit model archives, generated audio, settings, logs or build output. See [CHANGELOG.md](CHANGELOG.md) for source changes.

## License

Application source uses [GPL-3.0-or-later](LICENSE). Kokoro, voices, sherpa-onnx, ONNX Runtime and other components retain their own terms; see [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md). Application licensing does not relicense the model.
