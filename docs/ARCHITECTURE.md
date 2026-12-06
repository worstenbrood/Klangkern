# Klangkern architecture

Klangkern is a headless 8Ã—8 audio mixer and effects host for Raspberry Pi 5. The current system combines a native JACK engine, a Rust control API and a React web interface. MIDI routing and instrument hosting are tracked in the [roadmap](ROADMAP.md).

```mermaid
flowchart LR
    UI[React web interface] <-->|HTTP and status WebSocket| API[Rust API]
    API <-->|Protobuf over Unix socket| ENG[C++ realtime engine]
    ENG <-->|Audio buffers| JACK[JACK and ALSA]
    JACK <--> IO[Physical audio ports]
    ENG <-->|Audio blocks via worker bridge| DSP[Isolated VST3 DSP workers]
    API -->|Supervises| DSP
    API --> STATE[Audio settings and presets]
    UI <-->|Editor WebSocket| PREVIEW[Rust preview service]
    PREVIEW <-->|Pixel capture and pointer input| X11[Plug-in editors in Xvfb]
```

## Realtime audio and routing

The C++ engine owns the JACK process callback, the mixer, effect routing and metering. The active JACK device determines the channel count up to eight inputs and eight outputs. Physical JACK port assignments and virtual signal routing are separate. Mono and stereo are two browser views over the same channels and patch state.

The callback uses JACK buffers and resources prepared by the control side. It performs no heap allocation, blocking IPC or waits. The engine smooths control changes and briefly fades affected outputs during virtual cable changes. It rejects feedback cycles, runs built-in DSP in-process, and aligns dry, wet and converging paths using transport and reported plug-in latency. VST3 block exchange runs through the worker bridge outside the callback's blocking path.

## Control plane and persistence

The Rust API serves the frontend and exposes channels, patching, the effects rack, audio settings, the VST3 library and presets. Its engine client exchanges length-prefixed Protobuf requests and replies over a Unix socket using [control.proto](../protocol/control.proto). The API publishes shared status snapshots and deltas. The browser requests detailed worker statistics while the **Status** view is open.

With `KLANGKERN_AUDIO_ENGINE` set, the API supervises JACK, the native engine and the VST3 worker broker. It applies audio device changes and attempts to restore the previous working configuration on failure. In a separately supervised audio setup, the API connects to the existing engine socket. Audio then has its own service lifecycle.

The API writes `audio-config.json` atomically. It stores per-device port assignments, mixer routing and the effects rack. Presets can save and restore audio, mixer and effects separately. Rack state includes parameters, bypass, Dry/Wet, cables and slot colors. A saved slot can retain its state while its plug-in is missing. Startup uses explicit routing and muted outputs. Loading a preset's Mixer section restores its mute and solo states.

## Plug-ins and native editors

The rack supports built-in effects and optional Linux ARM64 VST3 plug-ins. Experimental Windows x64 VST3 support adds Wine, Box64 and a Windows worker on a 4 KiB kernel. Scanning and external DSP use separate worker processes. The Rust supervisor brokers the transports, and worker startup can be deferred until audio processing needs the plug-in. Uploads are architecture-checked and scanned in isolation before installation.

The library's **Rescan catalog** action scans in the background. The supervisor stages launch registrations and sends a Protobuf `Vst3CatalogUpdate` over the existing engine socket. The engine validates and replaces the catalog on its control thread. The realtime callback uses rack plans and DSP metadata published in its rack snapshot. The update preserves existing rack workers and routing. A Raspberry Pi 5 test at 48 kHz with 1024-frame JACK dummy buffers added and removed Dragonfly Hall Reverb while passing audio through ADelay. Both process IDs stayed the same, the engine recorded zero additional XRUNs and the signal monitor found zero silent blocks across 184 blocks.

The optional editor service runs plug-in editors in Xvfb, separately from their DSP instances. The Rust bridge uses XDamage and pixel comparison to send changed regions to browser canvases. It captures subscribed editor views and forwards mouse or touch input. Exposed parameter edits are synchronized with the rack. Plug-in-private editor state stays with the editor instance. The appliance preview service reads the audio supervisor’s VST3 catalog, including bundle paths and class IDs. After a successful live rescan changes that catalog, preview clients reconnect and use the updated list without restarting the audio engine. The preview service warms Linux editors for effects in the live rack. It pauses an editor when its last viewer leaves and releases the editor when the effect is removed. Windows previews can share one Wine editor host.

Up to eight browser connections share a preview session and one capture per open editor. A new subscriber receives a complete frame before any deltas. The capture uses the highest requested frame rate among that editor's subscribers. The first subscriber controls the editor until they leave, then control passes to the next subscriber. Capture stops when the last subscriber leaves. A slow connection is closed if its send queue fills so other viewers can continue.

## Deployment and source layout

The audio API listens on loopback. The optional OS LAN profile uses a systemd socket proxy to serve HTTP to private IPv4 clients. This profile grants control to clients on the trusted LAN. The optional preview service has its own loopback port and uses a same-origin WebSocket route through the web proxy. See the [OS guide](../os/README.md) for staging, service setup and image verification.

| Area | Source |
| --- | --- |
| JACK lifecycle, audio callback and rack resources | [engine/runtime](../engine/runtime) |
| Signal processing and patch routing | [engine/dsp](../engine/dsp), [engine/routing](../engine/routing) |
| Native engine IPC and VST3 workers | [engine/ipc](../engine/ipc), [engine/vst3](../engine/vst3) |
| HTTP routing, IPC client and settings | [api/src/http](../api/src/http), [api/src/engine](../api/src/engine), [api/src/settings](../api/src/settings) |
| Status streaming and editor transport | [api/src/streaming](../api/src/streaming), [api/src/editor_preview](../api/src/editor_preview) |
| React views and feature components | [web/src/views](../web/src/views), [web/src/components](../web/src/components) |
