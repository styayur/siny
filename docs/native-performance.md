# Native performance and offline measurements

The `native_latency` example exercises Siny's production native backend using
synthetic text and in-memory audio. Its latency metric ends at the first generated
audio chunk. Windows hotkey arrival and physical playback onset require the
separate device acceptance probes.

Build with the reviewed sherpa-onnx 1.13.8 native library and matching MSVC
toolchain configured as described in [build-native.md](build-native.md).

```powershell
cargo build --locked --release -p siny --no-default-features --features sherpa --example native_latency
```

The runners require Windows and Python 3.11 or newer. `measure_native.py` also
requires `psutil`. Set `SINY_TEST_KOKORO` and `SINY_TEST_ASR` to the reviewed local
models, or use the existing `.test-model` directories prepared by Siny's scripts.
Keep models and any audio outside version control.

```powershell
python scripts/measure_native.py smoke
python scripts/measure_native.py matrix
python scripts/measure_native.py controlled --tag controlled-
python scripts/measure_native.py cancel
python scripts/measure_native.py numbers
python scripts/measure_offline.py
python scripts/measure_native.py summary
```

`--output` selects an evidence directory. `--program` selects a previously built
native probe. `measure_native.py --tag` gives new runs distinct filenames.
Existing per-run evidence is preserved, so use a new tag for another execution.
The summary can be regenerated from completed JSON records.

## Timing and resource evidence

The matrix compares one, two and four inference threads, short English and mixed
text, model preloading, a preliminary synthesis, and longer text. Each process
records its first request separately from model reuse. Filesystem cache state
and other host workloads remain uncontrolled. The first request represents a
fresh process, and all comparisons must retain those host conditions.

The summary reports median p50, nearest-rank p95, sample counts, process timeouts,
failed and incomplete processes, completed iterations and requests above 20 seconds. A
successful exit can still contain requests above the latency threshold.
Preloading duration and synthesis-prime model initialization have separate fields
from the following measured requests.

Each run records the source commit, tracked diff hash, probe source hash, runner
hash and executed binary hash. Summary groups include the binary hash. A build
from uncommitted probe source must retain that source hash when referring to its
base commit.

The runner samples process RSS, private bytes, CPU and host CPU during three-second
idle windows before load, after reuse and after unload. CPU percentages use one
logical core as 100%. Idle statistics exclude the first 500 ms and last 100 ms of
each window. These sampled windows describe the probe and its loaded models.
Desktop idle behavior has separate foreground and tray acceptance evidence.

## Cancellation and pronunciation

Cancellation uses the production scheduler, preloads the model, cancels a
streaming request and submits a recovery request. The trace records whether text
preparation had completed before cancellation. Runs that cancel before backend
readiness need to be identified when assessing in-flight cancellation.

The number corpus covers fourteen English, Chinese and mixed fixtures. Fixed
normalization expectations remain part of the result. Kokoro generates the audio
and SenseVoice returns a diagnostic transcript using local models. Report the
actual transcript and its limitations for each fixture. Issue #11 requires
verification of spoken pronunciation in both languages. Neither that issue nor
`docs/acceptance.md` prescribes human listening as a mandatory method.
Inverse text normalization can turn spoken numerals into digits, which obscures
their spoken form. Additional recognition with that normalization disabled can
provide more specific evidence. Human listening has not been performed.

## Network isolation

`measure_offline.py` creates a temporary Windows AppContainer with zero
capabilities and checks the suspended child's actual token before running it.
It grants the container read and execute access to a dedicated model copy in the
evidence directory. The container writes results into its own `LocalState`
directory, and the launcher copies the results into the evidence directory before
profile cleanup. This also works when the evidence directory's inherited
permissions prevent changing its integrity label.
The host establishes a reachable local listener before and after the child runs.
The child must fail to connect with permission denied or a timeout, and the
listener must receive no child connection. A timeout alone cannot establish
isolation. The launcher also requires the actual AppContainer token, zero
capabilities, and a fresh profile for which it adds no loopback exemption.
The original socket error kind and code are retained. `network_denied` means
the child specifically received permission denied. `network_probe_blocked`
also covers a timed-out connection under the independently verified isolation.
All fourteen number fixtures must complete.

The result includes the child PID, token state, capability count, exit status,
network denial, normalization results and profile cleanup status. The launcher
uses a minimal child environment and limits cleanup to its own process and
temporary profile. Staged model copies remain local for evidence inspection.
Sampled socket counts from the ordinary benchmark provide additional
observations. The AppContainer run supplies the enforced offline evidence.

## Windows endpoint measurements

Coordinate a clipboard and audio window with other desktop work. The playback
runner restores clipboard data only while it still owns the clipboard sequence.
It starts a dedicated candidate process and terminates that child after each
case. Use a quiet output endpoint and keep the desktop unlocked.

```powershell
uv run --offline --python 3.12 --no-project --with soundcard==0.4.6 --with "numpy==1.26.4" --with psutil==7.2.2 --with pywin32==312 python scripts/measure_playback.py --archive dist/windows/siny-v0.1.0-alpha.3-windows-x64.zip --kokoro .test-model/kokoro-multi-lang-v1_0 --output work/playback-foreground.json --source (git rev-parse HEAD) --fixtures english_short mixed_short
```

This command uses previously cached Python dependencies. Build verification
beside the archive supplies the actual application commit and binary hash.
`--verification` selects another verification file. The supplied `--source`
identifies the PR revision being evaluated. Check its tree against the candidate
application commit before associating results with that source revision.

The runner calibrates WASAPI loopback with a synthetic tone, dispatches the real
Ctrl+Alt+S shortcut and detects three consecutive 20 ms blocks above the
measured noise threshold. It records capture warnings and keeps partial cases,
timeouts and malformed trace diagnostics. Read `conclusion` as execution
completion and evaluate latency and capture quality separately.

Endpoint loopback establishes when rendered digital output was received by the
probe. Capture buffering and scheduling contribute to this interval. Acoustic
onset at a physical speaker requires an acoustic reference. The optional
`--asr` model path enables ephemeral recognition of the synthetic short fixture.
That transcript provides diagnostic evidence about generated speech.

## December 3, 2026 findings

The historical GUI measurements below used production tree
`f2b4805b0f79fa2a5d891ad6ec81bb6eb19c17b9`.
PR head `4017262ac3e251ef9cd6a48d4839fa07996ead4e` and its CI merge commit
`06c9c429921fa6a601d30f2b87ae12057dc5aa60` have this same tree.
The candidate GUI binary SHA-256 is
`8d15bd7fdc4f3206666f6bb28aefdfa68938689446cc57fd76c484619df33d1c`.
Its package filename retains the Alpha.2 version string. Later runners identify
`9578d4d506a428b4adacd72556f2e47f3c806e6a` as their caller source revision.
The application commit, caller source and probe binary identities are recorded
independently. A subsequent Alpha.3 release binary needs its own exact-commit
native and desktop qualification.

The native matrix completed 174/174 requests across 36 processes, with zero
process timeouts and nine requests above 20 seconds. The probe uses the
production backend without an audio device. Each first-request distribution
has three samples. Warm distributions have 15 samples for unprimed short text,
nine for primed short text and six for long text. p95 uses nearest rank, so the
first-request p95 is the largest of three observations.

| Threads | Fixture | Priming | First p50/p95 ms | Warm p50/p95 ms | Requests above 20 s |
| --- | --- | --- | --- | --- | --- |
| 1 | English short | None | 6048 / 19881 | 2783 / 3108 | 0 |
| 1 | Mixed short | None | 4463 / 9586 | 1395 / 1651 | 0 |
| 2 | English short | None | 4632 / 25088 | 1922 / 3454 | 1 |
| 2 | Mixed short | None | 4242 / 37691 | 848 / 1269 | 1 |
| 4 | English short | None | 22596 / 33960 | 1543 / 3352 | 2 |
| 4 | Mixed short | None | 21246 / 30840 | 1061 / 3702 | 2 |
| 2 | English short | Model | 2404 / 5724 | 1956 / 3440 | 0 |
| 2 | Mixed short | Model | 1301 / 2019 | 1091 / 2203 | 0 |
| 2 | English short | Synthesis | 1873 / 4187 | 1885 / 4057 | 0 |
| 2 | Mixed short | Synthesis | 2169 / 2398 | 849 / 1271 | 0 |
| 2 | English long | None | 16406 / 21917 | 1711 / 1890 | 1 |
| 2 | Mixed long | None | 22686 / 25018 | 830 / 1049 | 2 |

Priming work precedes the measured first request. Model preloading itself took
p50 19615 ms for English and 14374 ms for mixed text. Synthesis priming took
p50 3077 ms and 5795 ms, with p95 28611 ms and 24205 ms. These costs must be
included when judging startup behavior. The two-thread English probe's idle
RSS medians were 7.96 MiB before loading, 627.6 MiB after reuse and 35.2 MiB
after unloading. Its sampled idle CPU mean was 0% in those windows.

The foreground endpoint probe completed 12/12 requests across six cases.
English cold p50/p95 was 34678/38046 ms and warm p50/p95 was 2228/2598 ms.
Mixed cold p50/p95 was 16173/17825 ms and warm p50/p95 was 1191/1304 ms.
Three requests exceeded 20 seconds. Host CPU in the two-second idle snapshots
before requests ranged from 33.3% to 87.1%. The endpoint runner did not sample
host CPU continuously during synthesis.
The capture log contains 45 discontinuity warnings, which limit timing accuracy.
The audio device was ready before the first generated chunk in all 12 requests
and before model readiness in all six cold requests. Device initialization
already overlapped model loading.

Desktop cold/warm idle RSS medians were 103.2/625.3 MiB, private memory
149.8/670.0 MiB and single-core CPU 1.2/0.8%. These two-second snapshots
describe this loaded host. Separate tray and long-fixture endpoint observations
from December 2 cover the same production tree and binary and are retained.
The four-thread run that failed to produce audio within 20 seconds is also
retained under SHA-256
`6a3a447f3347f938d0102257c5251f13c929c681a1408edb3c0e9f4570941b57`.

Model reuse removes most repeated initialization work. Preloading spends that
work earlier and retains hundreds of MiB. Shared CPU load and filesystem caches
prevent a stable before/after improvement claim from these measurements.
The later controlled comparison below informs the thread-default decision.

### Host load and the slower phase-three observations

Siny requests in the initial matrix ran sequentially within each measurement
runner while the shared machine continued other work. Those initial datasets
do not establish a coordinated low-load experiment. The native runner sampled whole-host CPU throughout
each process, including inference and idle windows. The following percentages
include Siny's own inference load.

| Threads | Fixture | Priming | Host CPU p50/p95 % |
| --- | --- | --- | --- |
| 1 | English short | None | 45.6 / 76.2 |
| 1 | Mixed short | None | 45.7 / 85.8 |
| 2 | English short | None | 73.3 / 91.9 |
| 2 | Mixed short | None | 43.2 / 89.5 |
| 4 | English short | None | 61.6 / 99.2 |
| 4 | Mixed short | None | 58.2 / 95.2 |
| 2 | English short | Model | 51.5 / 97.7 |
| 2 | Mixed short | Model | 53.2 / 95.9 |
| 2 | English short | Synthesis | 63.6 / 100.0 |
| 2 | Mixed short | Synthesis | 41.0 / 70.5 |
| 2 | English long | None | 44.6 / 74.2 |
| 2 | Mixed long | None | 44.4 / 81.9 |

The phase-two records contain candidate CPU and RSS but lack whole-host CPU
telemetry. A low-load claim for that phase cannot be verified retrospectively.
Both phases used the same GUI archive. Median stage timings locate the observed
slowdown as follows. Each cell shows phase two followed by phase three, in ms.
The medians describe each stage independently and should not be added together.

| Fixture and state | Model initialization or lookup | First synthesis | Endpoint receipt after first chunk | Full endpoint interval |
| --- | --- | --- | --- | --- |
| English cold | 1903 / 28459 | 1414 / 1489 | 134 / 192 | 3459 / 34678 |
| English warm | 0.08 / 0.07 | 1316 / 2024 | 144 / 191 | 1478 / 2228 |
| Mixed cold | 1754 / 14414 | 702 / 1018 | 133 / 229 | 2597 / 16173 |
| Mixed warm | 0.08 / 0.07 | 637 / 907 | 141 / 226 | 798 / 1191 |

The cold slowdown concentrates in model initialization. Warm model lookup stays
below one millisecond while first synthesis and endpoint receipt take longer.
Observed concurrent load and capture discontinuities can contribute to these
differences. Missing phase-two host telemetry and uncontrolled filesystem caches
leave their individual contributions unresolved. A quiet, coordinated host
window is needed for a comparable before/after optimization claim.

All fourteen fixed normalization expectations passed, followed by real local
Kokoro synthesis and SenseVoice recognition. The diagnostic transcript retained
the numbers in the English fixtures. Adjacent mixed text recognized “cats” as
“guys”, and isolated English and Chinese numerals returned “3.” and “三？”
respectively. These normalized transcripts leave the spoken form of some
numeric tokens unresolved. That is an evidence limitation to investigate under
#11. The issue names no mandatory human-listening method or owner.

Three cancellation/recovery runs completed. One trace establishes text
readiness before cancellation, while two cancelled earlier. Cancellation return
times ranged from 73 to 1367 ms and recovery from 919 to 1176 ms. This evidence
covers the scheduler/backend path. The endpoint measurements above cover
playback startup.

## Controlled follow-up on December 3, 2026

The coordinated native matrix ran 30 processes and 150 requests sequentially,
rotating one, two and four threads and the two priming options. All requests
completed, with zero timeouts and zero requests above 20 seconds. Whole-host
CPU p50/p95 was 30/62%, including Siny. Compiler activity was absent from the
samples and the shared VM was paused. Desktop and security processes remained
active. Filesystem caches were uncontrolled.

| Threads | Fixture | Warm first chunk p50/p95 ms |
| --- | --- | --- |
| 2 | English short | 1426 / 1580 |
| 2 | Mixed short | 667 / 745 |
| 4 | English short | 1321 / 1413 |
| 4 | Mixed short | 445 / 662 |

Model priming cost approximately 2.2–2.8 seconds and synthesis priming
approximately 2.4–3.1 seconds. Those costs occur before the following request.
Reuse avoids initialization in an already loaded backend. The default
60-second idle unload releases most model memory. These observations support
retaining lazy loading and two threads.

The endpoint follow-up used the same GUI binary hash recorded above, with
application commit `06c9c429921fa6a601d30f2b87ae12057dc5aa60`.
The runner's source identifier was `9578d4d506a428b4adacd72556f2e47f3c806e6a`.
These identifiers have distinct roles. The final release executable requires
its own exact-binary qualification.

The endpoint runner now drains loopback while another thread dispatches the
shortcut, avoiding a 120 ms key-delay interruption in the 20 ms capture reader.
Six independent processes rotated the two/four-thread order. All 24 requests
completed. Calibration passed 6/6 times, with zero timeouts, requests above
20 seconds or capture warnings. Whole-host CPU p50/p95 was 24.7/53.7%, with
zero active compiler/VM samples.

| Threads | Fixture | Cold endpoint p50/p95 ms | Warm endpoint p50/p95 ms |
| --- | --- | --- | --- |
| 2 | English short | 3598 / 9837 | 1518 / 1599 |
| 2 | Mixed short | 2959 / 8938 | 797 / 798 |
| 4 | English short | 3279 / 11437 | 1080 / 1298 |
| 4 | Mixed short | 2517 / 13159 | 617 / 638 |

Each cell has three independent process samples. Nearest-rank p95 is the
maximum. Four threads lowered warm medians while the cold tails remained
variable. The earlier failed four-thread observation remains part of the
record. This configuration comparison leaves general short-text improvement
unproven. Endpoint receipt measures rendered digital output and includes
capture buffering and scheduling.

The AppContainer run used a verified token with zero capabilities, a listener
reachable from the host before and after execution, and a blocked child
connection. All fourteen normalization fixtures completed real Kokoro synthesis
and SenseVoice recognition. Recognition with ITN disabled returned `three`
for isolated English `3`, `三` for its Chinese counterpart, and `十二` and
`thirty` within the mixed fixture. Decimal/date punctuation and some English
numbers remain normalized or omitted by the recognizer, and `cats` was
recognized as `guys`. These transcripts support representative number-language
routing while retaining the recognizer's limits.

## Long-input preprocessing repair

Number preparation previously searched source prefixes and suffixes again for
each numeric token. Month detection also scanned and allocated the remaining
word at each character. The source-order context cursors now retain the closest
original language characters, and month detection bounds its work to the
nine-letter longest accepted month name.

A single optimized executable ran both implementations in alternating order,
using the original voice catalog. At 40,000 characters, the numeric-fixture
median fell from 782.4 to 4.8 ms and the long-word median from 741.9 to 0.98 ms.
There were three samples per implementation and fixture. At the supported
one-million-character input limit, the repaired implementation took 136.2 ms
for the numeric fixture and 13.3 ms for the word fixture. Those maximum-size
observations each have one sample.

This comparison ran after the shared performance window was released and
records host load alongside the measurements. The existing and repaired
implementations produced identical prepared text and route records across
15,000 generated input/voice cases. Existing numeral/date test expectations
are retained, with added long-input and consumed-token context regressions.
This measurement covers preprocessing alone. The model initialization and
audio endpoint results above predate the repair.
