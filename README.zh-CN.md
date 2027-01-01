# Siny

在 Windows x64 上离线听写和朗读。SenseVoice 负责识别，Kokoro 负责合成，两者按需加载。

[下载 alpha.3](https://github.com/styayur/siny/releases/tag/v0.1.0-alpha.3) · [English](README.md) · [验收记录](docs/acceptance.md) · [迁移范围](docs/parity-matrix.md)

## 安装

请先阅读 [alpha.3 的依赖风险提示](https://github.com/styayur/siny/releases/tag/v0.1.0-alpha.3)。便携包未经签名，也不包含主线后续的依赖修复。请使用可信的输入文件和模型。根据 `SHA256SUMS.txt` 校验便携 ZIP 后完整解压。模型需单独安装，程序运行时不会自动下载。
在 `siny.exe` 旁分别建立 `models/sensevoice` 与 `models/kokoro`，按 [SenseVoice](crates/tinystt/docs/model-provenance.md) 和 [Kokoro](crates/tinytts/docs/model-provenance.md) 的来源说明准备文件。也可在设置中指定绝对路径。

## 听写与朗读

下列功能对应当前源码，旧版二进制的支持范围以各自发布记录为准。

- 按住 Ctrl+Alt+D 听写，结果复制到剪贴板。自动粘贴默认关闭，开启后仅对仍有焦点的原应用生效。
- 按 Ctrl+Alt+S 朗读剪贴板，或在编辑器中朗读、导出 WAV。反向验证仅用于诊断。
- 可用命令行识别文件，无需麦克风。文本输出至标准输出，WAV 上限为 256 MiB 和一小时。

```powershell
.\siny.exe --file .\sample.wav --model-dir .\models\sensevoice --language en --num-threads 2
```

麦克风录音上限 60 秒，朗读和导出最多 100 万字符。录音会停止播放。默认不保留录音，开启后仅临时留在内存，保存调试录音必须手动选择。
关闭窗口默认继续在托盘运行，可用 **Exit Siny** 退出。设置保存在 `config/siny.toml`。

在 **Settings & models** 中选择 **Import TinySTT config…** 或 **Import TinyTTS config…**，打开原应用的 TOML 文件。Siny 会按原应用目录解析相对路径，并将已知音色名映射到对应编号。核对模型路径、线程数和自动粘贴选项后，选择 **Save & apply**。保存成功后立即生效，失败时沿用之前的设置。原文件保持不变。

共享术语区分大小写，优先匹配最长的子串，替换后不再重复处理。也可以退出 Siny 后手动编辑 `config/siny.toml`。若有 `terms = []` 空列表，请删去这一行。保留已有的 `[[terms]]` 条目，按以下格式在文件末尾新增条目。

```toml
[[terms]]
from = "recognised spelling"
to = "preferred spelling"
```

## 构建和许可

构建需要 Windows x64、Python 3.12、稳定版 MSVC Rust 和 MSVC 14.51 或更新版本。Windows 10 尚未通过真机验证。见[构建命令](README.md#build-and-verify)。原生验收需构建发行模式的命令行程序与两个验收程序，并保留原生库路径。验收会逐文件对照两个模型归档，打包时复核模型、程序、库、锁文件、提交与运行批次。
Windows CI 单独保存候选构建回执，记录便携 ZIP、源码包、校验清单和验收报告的摘要，以及归档成员和完整 Cargo 锁文件中的依赖。后者包含其他平台的依赖，不代表二进制链接实测或正式发行资格。

TinySTT 和 TinyTTS 的原仓库均已归档。子目录里的第三方声明记录原独立应用的依赖。当前工作区共用[原生构建补丁](third-party/sherpa-onnx-sys/README.md)和 [Cargo.lock](Cargo.lock)。锁文件还列出了原说明遗漏的 TinyTTS Windows 依赖 `clipboard-win`。

Siny 与 TinySTT 采用 [AGPL-3.0-only](LICENSE)，TinyTTS 保留 [GPL-3.0-or-later](LICENSE-GPL-3.0)。组合程序适用两项许可的第 13 条，包括网络交互义务。请保留原许可与[第三方声明](THIRD_PARTY_NOTICES.md)。
