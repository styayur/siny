# Siny
Scope: Siny and imported TinySTT/TinyTTS only. Preserve both source histories and licences.
Use normal PRs and current required checks. No bypass, retired evidence/R3/R4 gates,
model calls in governance, hidden advisories, or premature legacy repository archival.
Run cargo fmt --all -- --check, cargo clippy --workspace --all-targets --all-features -- -D warnings,
cargo test --workspace --all-features, cargo audit and Python trust-boundary tests.
Native inference and Windows/device acceptance require real execution, not mocks.
Record missing evidence explicitly. Never commit models, audio, secrets or personal data.

## Documentation

Update the existing guide first. Keep commands, release limits and safety notes
consistent across English and Chinese READMEs. Check examples against the code
and published artifacts. Link to canonical architecture and release records.
Keep work logs, agent handoffs and historical checklists out of the README.
