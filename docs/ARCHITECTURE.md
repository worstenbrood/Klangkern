# Architecture and product brief

The React app keeps route entry points in `web/src/views`. Components are grouped by feature under `web/src/components`: audio controls, effects, native editor, patchbays, presets, settings, and system meters. The Rust API keeps the editor catalog, X11 capture, and interaction transport in separate modules under `api/src/editor_preview`.
KLANGKERN — ENGINEERED FOR NOISE. Working name selected by owner; trademark/domain availability not checked. Standalone headless studio effects processor, MIDI router, mixer and virtual instrument host; intended for hardware techno/Schranz setups, including TD-3 and TR-8S.

Target: Raspberry Pi 5, Raspberry Pi OS Lite 64-bit, PiMIDI 2 in/2 out, Raspiaudio 8xIN8xOUT. No desktop required for normal operation. Browser UI on LAN eventually, offline operation and last-known-safe preset restoration. Initial access via SSH tunnel only.

```mermaid
flowchart TD
 UI[React web UI] <--> API[Rust API / REST and WebSocket]
 API <--> IPC[Length-prefixed Protobuf over a Unix socket]
 IPC <--> ENG[Native C++ realtime engine / future plugin graph]
 ENG <--> JACK[JACK / ALSA audio]
 JACK <--> HAT[8x8 analog audio HAT]
 ENG <--> MIDI[ALSA Sequencer / MIDI bridge]
 MIDI <--> PM[PiMIDI 2x2]
 API <--> DB[Future SQLite presets and mappings]
```

The Rust API exposes the mixer, effect rack, audio settings, VST3 folder and preset routes. It serves the React build and publishes shared status snapshots and deltas through a WebSocket. The API uses the existing Protobuf schema and writes the launcher configuration atomically. It binds to loopback. The C++ engine owns routing, realtime audio, metering and plugins. The Rust source is grouped into `http` for application state and routes, `endpoints` for request handling, `engine` for Protobuf and IPC, `settings` for persisted models and preset transactions, and `streaming` for WebSocket status. Constants live with the module that owns them, with shared engine limits and HTTP paths defined once. No automatic JACK connection. Inspect source for exact behavior. Proposed: Carla integration (evaluate external process vs library, licensing and crash isolation), LV2/VST3 and optionally CLAP, drag-and-drop node routing, mono/stereo buses, plugin parameter metadata and generic generated controls (native plugin GUI is not a browser UI), MIDI learn/CC/note routing/clock, plugin state, presets, metering, SQLite, authenticated upload and system status. Use React Flow or equivalent if appropriate. Native plugin scanning outside realtime process. Handle latency compensation and graph updates safely; reject feedback cycles initially. Preserve independent audio operation if API goes down.

On Linux, `KLANGKERN_AUDIO_ENGINE` enables the Rust audio supervisor in the API. It manages the named JACK server, scans plugin catalogs, passes worker pipes to the native engine, and restores the last working audio device when a change fails. The C++ callback continues to use the existing bounded queues. In installations with an independent audio service, leave supervisor mode disabled so stopping the API does not stop that service.

Audio starting point: 48 kHz, 128 frames, 3 periods; try 256 if unstable, then 64 if stable. These are targets, not verified supported settings. Measure analog round-trip with loopback and count XRUNs under load. Aim below 10 ms if feasible. No guaranteed performance.

References (vendor/project links, not independently revalidated in this packaging step):
- https://blokas.io/pimidi/
- https://raspiaudio.com/product/8xin8xout/
- https://github.com/falkTX/Carla
- https://github.com/mod-audio/mod-host
- https://www.raspberrypi.com/software/

Potential native plugins to investigate: LSP, x42, Airwindows, Dragonfly, Calf, Surge XT, Dexed, Guitarix. Check each release architecture, plugin format and license; none bundled.
