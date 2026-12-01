# KLANGKERN — agent instructions
Read README.md, docs/ARCHITECTURE.md, docs/ROADMAP.md and docs/hardware/MEASUREMENTS.md before changing code. The goal is a standalone 8×8 audio/MIDI effects and instrument host on Raspberry Pi 5 ARM64. Existing software is an initial direct-monitor prototype, not a plugin host.

## Working rules
- Preserve the native C++ realtime engine boundary; no heap allocation, locks, logging, IPC or blocking calls inside audio callbacks. Smooth gain/bypass, handle non-finite samples, track XRUNs.
- Keep the Rust API and React as separate control-plane layers; use Unix socket IPC. Prefer typed contracts, validation and tests. UI failure must not interrupt audio.
- Never auto-connect physical outputs or unmute on first boot. Explicit user-controlled routing, low-volume testing and safe recovery. No public API without authentication. Plugin binaries are executable untrusted code; authenticate uploads, validate architecture, scan in isolated processes, constrain permissions and prevent path traversal.
- Target native Linux aarch64 plugins. Do not promise Windows or x86 VST compatibility. Evaluate Carla native API and licensing before embedding; verify exact release support for VST3/LV2/CLAP, ARM64 and headless operation. Do not claim compatibility without a test.
- Verify exact vendor driver instructions and kernel compatibility before modifying boot config. Do not guess GPIO overlays or device identifiers. Preserve existing config and provide rollback.
- Keep tests runnable without physical hardware where possible; distinguish host tests, ARM64 builds and physical Pi verification. Report failures and untested items.
- Mechanical drawings: measured values override artistic renders. Do not derive production CAD dimensions from render labels. Keep dimensions parametric; test port fit with thin coupons before printing a full ASA case.
- Work incrementally; first inspect existing source and run baseline tests, then implement the next smallest end-to-end milestone. No need to rewrite the project. Document commands, decisions and reproducible test results. Never commit credentials or third-party plugin binaries.
