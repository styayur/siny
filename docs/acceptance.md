# Acceptance and migration gate

The original [migration plan](parity-matrix.md) covered tray controls, background
operation, dictation copy and opt-in paste, legacy settings import, the WAV CLI,
editable language, terms and idle settings, named voices, optional debug recording
and streamed reading and WAV export. TinySTT and TinyTTS are now archived.

[Alpha.2](https://github.com/styayur/siny/releases/tag/v0.1.0-alpha.2) records the
migration build and known clipboard latency and numeral pronunciation issues.
[Alpha.3](https://github.com/styayur/siny/releases/tag/v0.1.0-alpha.3) records
Windows 11 x64 checks for commit `a04f29d5b73f1ff153f3f7954ca1c75f70703bb6`,
including a slow cold request and capture warnings. See `desktop-acceptance.json`
and `verification.json` on each release. Physical Windows 10 compatibility and
general speech accuracy remain unverified.

## Checks for a new build

Run the probes against the exact candidate. Check SenseVoice inference, Kokoro
English and Chinese speech, speed and voice coverage, unknown words, reverse
verification, cancellation and recovery. Exercise microphone capture, playback
pause/resume/stop, clipboard, shortcuts and the GUI on Windows. Check resource
use and the licence inventory separately. A passing CI run covers only the
tests it ran. Keep model and audio inputs local. Publish numerical reports and
hashes only.

## DSP evaluation

Push-to-talk bounds capture to 60 seconds. Neural VAD would add a model/load/RAM cost and
has not demonstrated a measured benefit; no VAD accuracy or latency improvement is claimed.
Recording stops playback (half-duplex), avoiding speaker feedback and the compute/latency
cost of AEC; simultaneous conversation / AEC remains deferred until a measured echo fixture
exists. Resampling is needed for actual device rates and 24 kHz TTS reverse recognition.
SenseVoice receives the actual synthesis sample rate through sherpa's native resampler.
The shared microphone path uses sherpa's bandlimited low-pass resampler. A deterministic
12 kHz tone at 48 kHz converted to 16 kHz gave RMS 0.0006614895, versus 0.3535534022 for
the inherited linear interpolation: approximately 54.56 dB less alias energy. Processing
took 0.0005967 seconds per second of fixture audio on Windows CI. This does not establish
speech-accuracy gains or a real microphone performance benchmark. TinySTT's separate
streaming linear resampler also has a boundary regression fix; it is not used for Siny capture.
No claim that ASR and TTS model weights can be merged is made. Shared terminology is a text
transform, and reverse recognition is an explicit diagnostic vulnerable to correlated errors.

## Design decisions

Desktop reader/dictator, one editable transcript, Listen → Text → Speak strip, adjacent
record/read actions, visible reverse transcript. Neutral paper/graphite and blue focus use
egui controls (0.37 at migration, 0.38 in this workspace), 4 px spacing base and 40 px action height.
No dashboard cards, animations or chat bubbles. Real window inspection is required.

The first integrated native round trip failed at 0.833 because SenseVoice ITN emitted
`1,2, three` for the spoken `One, two, three`. The comparison now canonicalizes standalone
English zero..ten tokens, with explicit equivalence and omission regressions. The input
sample and 0.85 acceptance threshold are retained. This does not provide general numeric,
date or multilingual semantic normalization. The GUI similarity remains diagnostic.
