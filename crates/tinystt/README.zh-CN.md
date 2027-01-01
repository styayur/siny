# TinySTT

使用 SenseVoice INT8 和 sherpa-onnx 的 Windows 离线按键语音识别工具。

[English](README.md) · [v0.1.0 下载](https://github.com/styayur/TinySTT/releases/tag/v0.1.0) · [详细使用参考](docs/USAGE.md)

原 TinySTT 已归档。v0.1.0 下载和识别示例仅对应原便携包。日常使用及配置迁移请参阅 [Siny](../../README.zh-CN.md)。

**早期预览版。** 按住 `Ctrl+Alt+D` 说话，松开后识别并复制文字。本地 CPU 推理不会上传音频或识别结果。未签名便携包和源码构建都需要另行下载模型。

## 真实识别输出

解压 v0.1.0 便携包并放好模型后，在程序目录运行：

```powershell
.\TinySTT.exe --file .\models\sensevoice\test_wavs\en.wav --model-dir .\models\sensevoice --language en
```

09-10-2026 记录的实际 stdout：

```text
The tribal chieftain called for the boy and presented him with 50 pieces of code.
```

这是模型附带样本的原始结果；最后一个词保留原样，不是准确率基准、麦克风验收或 GUI 截图。见[运行来源与捕获限制](docs/architecture/DEMONSTRATION.md)。

## 安装与首次运行

使用 Windows x64。从 [v0.1.0](https://github.com/styayur/TinySTT/releases/tag/v0.1.0) 下载 ZIP 及 `SHA256SUMS.txt`，逐项核对文件名和完整 SHA-256 后解压。便携包包含 EXE、配置示例、声明和模型占位目录，不含模型。包未签名；校验和只能确认与公开包一致，不能代替代码签名。

在解压目录下载固定版本的 SenseVoice，**先校验再解压**，然后移到默认目录。以下适用于新安装，不要覆盖已有 `models/sensevoice`。

```powershell
New-Item -ItemType Directory -Force models | Out-Null
curl.exe -L -o sensevoice.tar.bz2 `
  https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17.tar.bz2

Get-FileHash .\sensevoice.tar.bz2 -Algorithm SHA256
$expected = '7D1EFA2138A65B0B488DF37F8B89E3D91A60676E416F515B952358D83DFD347E'
if ((Get-FileHash ./sensevoice.tar.bz2 -Algorithm SHA256).Hash -ne $expected) { throw 'Model checksum mismatch' }

tar -xf .\sensevoice.tar.bz2 -C .\models
Move-Item `
  .\models\sherpa-onnx-sense-voice-zh-en-ja-ko-yue-int8-2024-07-17 `
  .\models\sensevoice
Remove-Item .\sensevoice.tar.bz2
```

EXE 旁需有 `models/sensevoice/model.int8.onnx` 与 `models/sensevoice/tokens.txt`。保留 `test_wavs` 可运行上方示例。约 156 MiB 的模型有独立许可，见[来源记录](docs/model-provenance.md)。缺少模型时应用列出搜索路径，不会自动下载。

```powershell
.\TinySTT.exe
```

在 Windows 允许麦克风访问，等待模型加载后按住快捷键说话并松开。也可用 Record / Stop / Cancel；结果自动复制到剪贴板。自动粘贴会向当前应用插入文字，因此默认关闭。

## 从源码构建

在 Windows x64 上克隆 Siny，进入工作区根目录。按[构建说明](../../README.zh-CN.md#构建和许可)准备 MSVC 14.51 或更新版本、Rust 和 Python 3.12。运行以下命令准备已核验的原生库并构建 TinySTT。

```powershell
git clone https://github.com/styayur/siny.git
cd siny
rustc -vV
python scripts/prepare_native.py
$env:SHERPA_ONNX_LIB_DIR = (Resolve-Path '.native/siny-sherpa-1.13.8-ort-1.28.3-win-x64-static-MT/lib').Path
cargo build --locked --release -p tinystt
```

将模型放入 `target/release/models/sensevoice` 后运行 `target/release/TinySTT.exe`，或指定模型目录。便携包用户不需要 Rust / C++ 工具。

## 功能、配置与限制

支持中文、英文、粤语、日语和韩语，单个复用 ASR worker，60 秒有界录音，托盘控制、剪贴板、可选调试 WAV 导出及无麦克风 WAV CLI。小于 250 ms 的录音被忽略，识别忙碌时拒绝新录音。没有 VAD、流式部分结果、说话人分离或运行中 ASR 取消。

设置在 EXE 旁的 `config/config.toml`，见 [config.example.toml](config.example.toml)。模型目录、线程数（1/2/4）和语言修改后重启；快捷键、麦克风和自动粘贴在保存/下次录音生效。[详细配置及 CLI 参数](docs/USAGE.md#configuration)保留全部字段。

无账号、遥测、更新检查或运行时 HTTP 服务；日志不含原始音频和完整文本。剪贴板及主动导出的 WAV 仍须妥善保管。模型识别质量、麦克风驱动和快捷键冲突需要真实设备验收，模拟测试不能替代。取消录音仅丢弃推理前的缓冲，不中断已运行的 ASR。

架构图唯一维护源见[英文版](README.md#architecture)；[源码依据](docs/architecture/README.md)及[线程与状态](docs/architecture.md)说明录音、串行识别和错误边界。当前组件由 Rust 将录音混合为单声道，再由 sherpa-onnx 重采样至 16 kHz。

## 测试、贡献与后续工作

在 Siny 根目录中保持上面的原生库环境变量，运行以下命令。

```powershell
cargo fmt --all -- --check
cargo clippy --locked -p tinystt --all-targets --all-features -- -D warnings
cargo test --locked -p tinystt --all-features
```

单元测试使用模拟识别器。完整检查见 [Siny Windows CI](../../.github/workflows/ci.yml)。另见[贡献指南](CONTRIBUTING.md)、[Issues](https://github.com/styayur/siny/issues)、[安全报告](SECURITY.md)和 [CHANGELOG.md](CHANGELOG.md)。[历史路线图](docs/USAGE.md#roadmap)记录原预览版计划。

## 许可证

应用源码为 [AGPL-3.0-only](LICENSE)。SenseVoice、sherpa-onnx、ONNX Runtime 等保留原条款，见[第三方声明](THIRD_PARTY_NOTICES.md)与[模型来源](docs/model-provenance.md)。
