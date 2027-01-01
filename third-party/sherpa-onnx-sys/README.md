# sherpa-onnx-sys 1.13.8 ZIP build-dependency backport

Siny uses the local TinyTTS backport of the Apache-2.0 crate across the workspace.
[BACKPORT.json](BACKPORT.json) identifies the verified crates.io archive and lists
upstream digests for 19 files. Its omissions list accounts for the other three
files in the archive. The licence and all 15 FFI source files are unchanged.

Cargo resolves the local package as `1.13.8+tinytts.zip9.1`. Its build script uses
`UPSTREAM_NATIVE_VERSION = "1.13.8"` for archive names and URLs. The native ABI
remains 1.13.8. The backport pins the ZIP build dependency to 9.1.3 and returns
build errors through `Result`. Invalid native inputs still fail the build.
The [workspace lockfile](../../Cargo.lock) records the resolved dependencies.

The ZIP API occurs only in the upstream iOS XCFramework extraction branch. Siny Windows builds require an explicit qualified SDK path and disable automatic upstream downloads. That SDK retains the sherpa 1.13.8 ABI and twelve original libraries, including eSpeak fallback, while replacing onnxruntime.lib with source-built ORT 1.28.3. The original ORT 1.28.2 library is a build-bootstrap input only. See [the SDK manifest](../../docs/native-sdk.json) and [the build recipe](../../native/ort) for exact sources and hashes. Updating ZIP does not assert that Windows exposed the iOS extraction vulnerability or claim an iOS device test.

Keep the root provenance test, native inference/cancellation/WAV acceptance, native input integrity checks and existing strict native build gates. Remove this fork only after an upstream supported dependency chain and full speech compatibility have been verified.
