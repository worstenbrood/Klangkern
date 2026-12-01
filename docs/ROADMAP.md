# Development milestones

0. Baseline: inspect prototype, run DSP unit test, full CMake/Cargo/npm builds on a suitable environment; pin dependencies and add reproducible build/test scripts. Audit IPC framing/timeouts, error responses, signal handling, stale sockets, peak behavior, gain smoothing and safe mute. Add tests for invalid commands, API failures and clipping/non-finite input.
1. Pi bring-up: install minimal ARM64 OS, vendor drivers, confirm simultaneous HAT detection and GPIO coexistence. Collect aplay/arecord/aconnect/jack_lsp output; confirm all 8 inputs and outputs, MIDI 2×2, channel ordering and rates. Test one low-volume pair at a time; measure latency and XRUNs. Do not invent device IDs.
2. Plugin proof: verify Carla on ARM64, decide process/library boundary, document license. Discover a known native LV2 plugin and insert it in one safe JACK chain; change a parameter while streaming, bypass and unload. Repeat with a native VST3. Test missing/crashing plugins. No CLAP promise until proven.
3. Graph: typed plugin/port/node contracts, graph validation, explicit connections, stereo/mono adaptation, safe updates, parameter automation and state serialization. Test invalid/cyclic routes and disconnect/reconnect.
4. UI: dark industrial mixer, plugin browser/rack, patchbay, generic parameter controls, MIDI learn page, system metrics. Real data only; clearly label demo. WebSocket with bounded meter updates. Add keyboard accessibility and reconnect behavior.
5. MIDI: ALSA sequencer integration, note/CC routing, channel filtering, MIDI learn, clock and transport, loop protection and panic/all-notes-off.
6. Presets: SQLite and plugin state, atomic save/load, schema migrations, safe startup and missing-plugin handling. Offline operation. Authenticated LAN UI; optional mDNS klangkern.local; no default passwords.
7. Appliance: least-privilege systemd services, dependencies/restart policy, rollback, installer and reproducible flashable ARM64 SD image. Validate cold boots, power-loss recovery, thermal load and sustained audio.
8. Case: parametric OpenSCAD/STEP/STL design after remaining measurements; print test coupons, verify all connectors and cooling, then prototype enclosure and revise. Hardware photos and two visual concepts included.

Definition of done for each milestone: source + tests + documentation + explicit evidence of what was actually executed. Physical tests are pending until the owner runs them or grants suitable access.
