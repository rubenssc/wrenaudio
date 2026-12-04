## Summary

Describe the change and why it is needed.

## Checklist

- [ ] Follows `design-system/wrenaudio/MASTER.md` (if UI changed)
- [ ] Updated `docs/PROTOCOL.md` and `protocol/test_vectors.json` (if wire protocol changed)
- [ ] `cargo fmt --check`, `cargo clippy`, and `cargo test --workspace` pass (Windows)
- [ ] `./gradlew testDebugUnitTest assembleDebug` pass (Android)
- [ ] Verified standby power/memory footprint and latency did not regress
