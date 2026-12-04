# KLANGKERN — 0.4.4

Native JACK 8×8 monitoring, per-channel gain/mute/peak, Unix socket control, Rust REST API (Axum and Tokio), React mixer and optional VST3 rack hosting. All channels boot muted. Gain is linear (0–2). No limiter: use low amplifier volume and avoid feedback loops. No network authentication yet; bind to loopback and use SSH forwarding only.

## Web interface

The screenshots show a running 8×8 rack on a Raspberry Pi 5. The preset examples use demonstration names.

### Mixer

Mono mode gives each channel its own gain, EQ, fader and meter controls. Stereo mode pairs adjacent channels and keeps separate left and right meters.

![Mono mixer with eight independent inputs and outputs](docs/screenshots/mixer-mono.png)

<details>
<summary>Stereo mixer and mixer patchbay</summary>

The stereo mixer links controls per pair. The mixer patchbay shows virtual cables and hardware port assignments in both modes. Stereo pairs retain separate hardware port selectors for left and right.

![Stereo mixer with paired channels and separate meters](docs/screenshots/mixer-stereo.png)

![Mixer patchbay in mono mode](docs/screenshots/mixer-patchbay-mono.png)

![Mixer patchbay in stereo mode](docs/screenshots/mixer-patchbay-stereo.png)

</details>

### Effects

The rack puts plug-in parameters next to the enable switch, Dry/Wet control and removal button. The effects patchbay shows the signal chain, with individual jacks in mono mode and grouped stereo jacks in stereo mode.

<details>
<summary>Effects rack and both patchbay modes</summary>

![Effects rack with built-in, Linux VST3 and Windows VST3 effects](docs/screenshots/effects-rack.png)

![Effects patchbay with separate jacks](docs/screenshots/effects-patchbay-mono.png)

![Effects patchbay with stereo pairs](docs/screenshots/effects-patchbay-stereo.png)

</details>

<details>
<summary>Native Linux and Windows VST3 editors</summary>

The view button on a VST3 slot switches between Klangkern's parameter controls and the plug-in's own editor. The rack's Dry/Wet control stays available in either view.

![Native Linux VST3 editor for Dragonfly Hall Reverb](docs/screenshots/native-linux.png)

![Native Windows VST3 editor for Valhalla Supermassive](docs/screenshots/native-windows.png)

</details>

### Presets

Choose which sections to save or restore. Removing a preset opens a confirmation dialog.

<details>
<summary>Preset list, save, load and remove</summary>

![Available presets](docs/screenshots/presets.png)

![Save preset dialog with section choices](docs/screenshots/preset-save.png)

![Load preset dialog with section choices](docs/screenshots/preset-load.png)

![Remove preset confirmation](docs/screenshots/preset-remove.png)

</details>

### Status and settings

Status groups services, audio workers, editors and scanners by type. It reports process state and proportional RAM usage. Settings covers the audio device, rack capacity, VST3 support and native preview controls. The plug-in manager lists installed bundles and provides upload, scan and removal controls.

<details>
<summary>Worker status, settings and VST3 plug-in manager</summary>

![Worker status grouped by type](docs/screenshots/status.png)

![Audio, rack, VST3 and preview settings](docs/screenshots/settings.png)

![Installed VST3 bundles and upload controls](docs/screenshots/vst3-library.png)

![VST3 bundle removal confirmation](docs/screenshots/vst3-remove.png)

</details>

### Mobile

The touch layout keeps the mixer and rack controls accessible on a narrow screen. Press and hold an effect row to start dragging it.

<details>
<summary>Mobile stereo mixer and effects rack</summary>

![Stereo mixer on a narrow touchscreen](docs/screenshots/mobile-mixer.png)

![Effects rack with touch-friendly parameter controls](docs/screenshots/mobile-effects.png)

</details>

## Target

The mixer has independent input gain (0–2×) and output faders in dB. Each fader starts at the 0 dB unity mark, adjusts from −60 dB to +3 dB in 0.1 dB steps, and has a bottom position of −∞ dB (silence). The API and presets store fader values as linear gain from 0 to about 1.413. Mute is on and solo is off at startup. If any channels are soloed, only those channels pass audio, subject to each channel's mute. Gain, volume, mute and solo changes ramp across one audio block.

In launcher-managed sessions, changing a virtual mixer cable saves the mixer patchbay for the active audio device in `audio-config.json`, including disconnected outputs. It is restored before audio processing starts. Mixer routing is stored under the named `mixer` patchbay, separately from physical JACK ports and any future effects patchbays.

Use **Stereomixer** at the top right of the mixer to pair adjacent channels in the mixer and mixer patchbay. The browser remembers this view preference, and saving the Mixer section of a preset stores it with the preset. Mixer controls act on both sides of each pair, while meters and hardware port selections remain independent. An unpaired last channel stays mono.

In **Effects**, add built-in Saturation or Trim instances and set their parameters and bypass. Use the patch icon to open the effects patchbay. The input jacks are at the top, effect rows are in the middle, and the output jacks and mute controls are at the bottom. Drag from a source to a destination, or click the two jacks in sequence. Several cables can feed an effect IN. The engine sums the signals before processing, for example IN 1 + IN 3 → Saturation → Trim → OUT 1. A source may feed several destinations, and each mixer output takes one source. Double-click a cable to unplug it individually, or use the unplug icon to clear an effect IN. The engine rejects feedback cycles. The engine briefly fades affected outputs out and in when a virtual cable changes. Choose **Mixer** on an output to restore its mixer route or **Off** to unplug it.

The launcher saves the rack, parameters and cables per audio device under `patchbays.<device>.effectRack` in `audio-config.json`. Saved racks start with outputs muted. Multiple VST3 effects can share the rack and be patched in series.

Use **Settings → Effects rack → Maximum loaded effects** to limit the number of occupied rack slots to 1–64. The default is 8. Upgrade the engine, API and web build together to use the expanded rack. Existing eight- and eleven-slot racks and presets retain their cables. Bypassed effects count. Lowering the limit keeps the current rack and blocks additions until space is available. Loading an effects preset that exceeds the limit requires raising it first. Changing the limit does not restart audio.

Drag an effect row to reorder the rack. On touchscreens, press and hold an effect row, then drag it. The effect's cables and color move with it, so signal order still follows the patchbay connections.

Stereo VST3 buses have independently patchable **L** and **R** jacks. Mono buses keep one jack. Multiple cables into the same input jack are summed. Existing stereo input cables are restored on both jacks to preserve their mix. Existing stereo output cables stay on **L**.
When updating an existing installation, rebuild and deploy the engine and VST3 probe together because worker blocks now carry both input and output channels.

The engine publishes its built-in plugin catalog in `effectPlugins` through `GET /api/status` and the status WebSocket. Each definition has a stable ID, display name and ordered parameter list with IDs, names, types, limits, defaults, steps and units. The rack renders numeric parameters as rotary knobs and boolean parameters as toggles. The engine validates parameter counts and values against the same definitions it uses for DSP.

Each output has a native three-band EQ before its fader, with fixed splits at 250 Hz and 2.5 kHz and up to ±12 dB per band. The bands start at 0 dB. The OUT meter measures the resulting signal after EQ, fader, mute and solo.

The browser receives mixer and effect changes over `/api/status/ws?configuration=1&delta=1&rackDelta=1`. While clients are connected, the API reads one shared snapshot from the engine up to ten times per second over the Unix socket. Each connection receives a full snapshot first, followed by changed status and channel fields. With `rackDelta=1`, effect rack changes include the revision and only changed slot fields, parameter indices and routes when the rack layout can be reused. Clients that omit `rackDelta=1` receive the full rack when it changes. The same stream tells clients when to refresh audio settings or the preset list. Reconnecting and changing the device or channel layout send a fresh snapshot. Clients can omit `delta=1` to receive full snapshots. HTTP `GET /api/status` remains available for diagnostics.

The patchbay lets each output select an input (1–8) or disconnect its source (0). An input can feed several outputs. Input gain applies to every route from that input. IN meters show the peak after input gain and before output volume, mute and solo. Routes reset to 1:1 when the engine starts, all outputs start muted, and physical JACK connections are made separately.
Raspberry Pi OS Lite 64-bit, Pi 5, PiMIDI and Raspiaudio 8xIN8xOUT. Install the vendor drivers for your exact OS/kernel first, following https://blokas.io/pimidi/ and https://raspiaudio.com/product/8xin8xout/. No device-tree overlays are assumed by this project. Check coexistence before proceeding.

## Build

Voor een minimale Pi 5-appliance staan de 4 KiB-kernelconfiguratie, optionele Wine/Box64-compatibiliteit en systemd-units in [os](os/README.md).
Install a stable ARM64 Rust toolchain from [rustup](https://rustup.rs/) and Node.js 22 (with npm). The API was built with Rust 1.100.1. Verify `rustc --version`, `cargo --version` and `node --version`.

```sh
sudo apt update
sudo apt install build-essential cmake pkg-config jackd2 libjack-jackd2-dev alsa-utils protobuf-compiler libprotobuf-dev
bash scripts/diagnose.sh
cmake -S engine -B engine/build -DCMAKE_BUILD_TYPE=Release
cmake --build engine/build -j4
(cd web && npm install && npm run build)
cargo build --locked --release --manifest-path api/Cargo.toml
```

The web header shows the version from `web/package.json` and the commit used for the build. When building from an exported source tree, set `KLANGKERN_GIT_COMMIT` to the full commit hash of that export.

The web views have bookmarkable URLs. The app loads each view when you first open it, and refreshing keeps the view selected by the URL.

| View | URL path |
| --- | --- |
| Mixer | `/mixer` |
| Mixer patchbay | `/mixer/patchbay` |
| Effects | `/effects` |
| Effects patchbay | `/effects/patchbay` |
| Presets | `/presets` |
| Worker status | `/status` |
| Settings | `/settings` |

Configure JACK realtime permissions through the package setup; log out and back in if group membership changes. Use `aplay -l` and `arecord -l` to find the exact ALSA card, replace CARD_ID below. Do not start a second JACK server if one already runs. Stop competing sound servers if they own the device.

Terminal 1:
```sh
jackd -R -d alsa -d hw:CARD_ID -r 48000 -p 128 -n 3 -i 8 -o 8
```
If device refuses these parameters, investigate supported hardware settings; try 256 frames. No claim that 128 frames works yet.

Terminal 2:
```sh
install -d -m 700 ~/.klangkern
./engine/build/klangkern "$HOME/.klangkern/engine.sock"
```
Terminal 3 (same user):
```sh
./api/target/release/klangkern-api
```
Run the binary from the repository root or set `KLANGKERN_WEB_ROOT` to the absolute path of the deployed `web/dist`. The API listens on IPv4 loopback on port 5080. Use `KLANGKERN_API_PORT` to change the port and `KLANGKERN_SOCKET` to override `~/.klangkern/engine.sock`. Existing launcher and API settings continue to live in `~/.klangkern`.

Verify `curl http://127.0.0.1:5080/api/status` and `jack_lsp -tp`. Ports are deliberately NOT auto-connected. With speakers turned down, connect only a known safe input/output pair (substitute actual JACK port names):
```sh
jack_connect system:capture_1 klangkern:in_1
jack_connect klangkern:out_1 system:playback_1
curl -X PUT http://127.0.0.1:5080/api/channels/1/gain -H 'Content-Type: application/json' -d '{"value":0.1}'
curl -X PUT http://127.0.0.1:5080/api/channels/1/mute -H 'Content-Type: application/json' -d '{"value":false}'
```
From workstation: `ssh -L 5080:127.0.0.1:5080 USER@PI_IP` then browse http://localhost:5080. Keep terminal open. Never expose API directly to untrusted networks.

### API contract tests

Run the Rust tests on Linux to include a mock engine over a real Unix socket. The HTTP and WebSocket smoke test uses an intentionally missing engine socket and leaves the audio configuration untouched. Run from the repository root.

```sh
cargo test --locked --manifest-path api/Cargo.toml
test_home=$(mktemp -d)
HOME="$test_home" KLANGKERN_API_PORT=15081 KLANGKERN_SOCKET="$test_home/missing.sock" ./api/target/release/klangkern-api
# In another terminal
python3 api/tests/offline_contract.py http://127.0.0.1:15081 --web
```

Omit `--web` when testing without a React build.

### Restore all eight physical outputs

JACK connections are runtime state and must be restored after JACK or the engine restarts. The web patchbay selects the input feeding each mixer output. The JACK connections below send those mixer outputs to the physical audio HAT.

The patchbay lets each mixer IN and OUT jack select a physical audio port exposed by the active JACK server, or **Off**. Mute an output before changing its hardware port. Mute all outputs fed by an input before changing that input's hardware port. The engine saves explicit selections, including **Off**, in `~/.klangkern/hardware-ports.conf` and restores them while all outputs are muted. If a saved port is unavailable at startup, that jack stays disconnected. For outputs without a saved choice, opt in to one-to-one defaults with `install -d -m 700 ~/.klangkern && touch ~/.klangkern/connect-physical-outputs`. New installations start with this fallback off.

With the speaker volume turned down, verify via `/api/status` that all eight outputs are muted and their output peaks are zero. Confirm the port names with `jack_lsp -p`, then run this in the same JACK session:

```sh
for channel in 1 2 3 4 5 6 7 8; do
  jack_connect "klangkern:out_${channel}" "system:playback_${channel}" || break
done
jack_lsp -c
```

Check that each `klangkern:out_N` is connected to its matching `system:playback_N`. Leave the outputs muted until you are ready to test at low volume.

### Inspect running workers

The **Status** tab groups services, VST3 audio workers and editors by type. It shows the process ID, activity and proportional resident memory (PSS) when Linux exposes it. A Wine worker's memory includes its sandbox processes. The browser enables worker samples on the existing status WebSocket while this page is visible and disables them when leaving it.

### Choose the ALSA device in Settings

For app-managed device selection on Linux, set `KLANGKERN_AUDIO_ENGINE=engine/build/klangkern` when starting the Rust API. The API supervises JACK and the engine and uses `KLANGKERN_SOCKET` for their Unix socket. Stop any existing JACK session using the same hardware first. Omit `KLANGKERN_AUDIO_ENGINE` to connect the API to an independently managed engine.

Choose a sound card, sample rate, PCM bit depth and buffer size under **Settings**, then select **Save**. The Pi stores these settings and each card's hardware routes together in `~/.klangkern/audio-config.json`. The launcher applies changes by reopening JACK and the engine while the API and browser stay open. Audio is briefly interrupted, and the mixer updates over WebSocket with the actual audio format and channel counts. Default settings are 48 kHz, Auto PCM and 256 frames with three periods. Explicit 16-bit and 32-bit choices are checked against the negotiated ALSA PCM format. A failed change reports an error and attempts to return to the last working settings. A card without a saved patch starts disconnected, and all outputs start muted after a switch.

### Save and load presets

Open the **Presets** tab and choose **Save preset** to name the current setup and select which sections to save. Search by name and select a saved preset from the list to choose which sections to apply. The list shows the date and time each preset was saved, with pages on desktop and more results as you scroll on mobile. Presets are stored in the same `audio-config.json` as the active settings.

To delete a saved preset, open it from the list, choose **Remove**, and confirm its name in the dialog.

- **Audio settings** stores the selected card, sample rate, PCM bit depth and buffer size.
- **Mixer** stores input gain, output faders, EQ, mute, solo, and the mixer and physical jack routes for that card.
- **Effects** stores the rack, parameter values, individual effect colors, rack cables and mixer-output effects. Older presets get default colors when loaded.

Loading routes or effects can briefly mute outputs. Loading Mixer restores the preset's mute and solo states. A format change on the same card preserves live Mixer and Effects settings unless their preset sections are selected. The launcher applies a different card's saved routing and safe startup defaults. A mixer preset requires its original card and compatible jacks.

On a loopback test API, `POST /api/presets` with `{"name":"Rehearsal","mixer":true,"effects":true}` saves those two sections. Change a gain and an effect parameter, then `POST /api/presets/<id>/load` with `{"effects":true}`. Check `GET /api/status` for the restored effect setting and the current gain. Repeat with `{"mixer":true}` to restore the gain. Run this with a named JACK dummy server and a separate configuration directory to avoid changing live audio.

On touchscreens, tap a rotary or fader to open the precision controls. Double-tap a rotary to reset it to its default. Swiping across the controls scrolls the page or mixer bank.

## Validation

Native engine sources are grouped under `engine/runtime` (JACK lifecycle and audio callback), `engine/dsp` (signal processing), `engine/routing` (rack and hardware routing), `engine/ipc` (Protobuf control and status), `engine/vst3` (plugin workers and bridges), and `engine/tests` (hardware-independent DSP tests). `engine/main.cpp` handles command-line arguments and signals. `engine/runtime/engine_config.hpp` holds engine defaults and control limits.

The engine and API generate their IPC types from `protocol/control.proto`. The Unix socket exchanges one binary request and reply per connection. Each frame starts with a four-byte unsigned big-endian size and is limited to 256 KiB. Serialization and validation run on the control thread. The API serves JSON over HTTP and WebSocket. The launcher and API share `audio-config.json`.

The mixer validates each input or output control against the corresponding physical JACK port count for the active card, up to the engine's eight-channel capacity per direction. A mixer route additionally validates its source against the input count. Source 0 disconnects the route.

For the multi-input rack check on JACK dummy, also feed a constant 0.125 into IN 1 and patch it to the same Saturation IN as IN 3. With Drive 3 and Trim at 0.5×, both routed outputs should peak near 0.353. Removing only IN 1 returns the peak to 0.286. This passed on the ARM64 Pi, along with restoring both cables after a restart and loading an older single-input rack.

`g++ -std=c++17 engine/tests/engine_tests.cpp -o /tmp/kk-test && /tmp/kk-test` covers rack chain resolution, fan-out, bypass, missing slots and cycle rejection. For an integration check, use a named JACK dummy server and a separate launcher home and API port. Send a constant 0.25 JACK signal into IN 3, patch Saturation (Drive 3) → Trim (Gain 0.5×) to OUT 1 and OUT 2, then unmute both dummy outputs. `/api/status` should report about 0.286 peak on both, or 0.571 when Trim is bypassed. Repatch while either output plays to check the fade and confirm the mute flags stay unchanged. Patching a feedback cycle must return HTTP 409. Restart the launcher and confirm the same rack and cables appear with all outputs muted. These checks passed on the ARM64 Pi with JACK dummy.

## Rust API migration validation

The same offline HTTP and WebSocket contract suite passed against the original .NET API and the Rust API. The Linux Rust tests verified status and command framing with a mock engine over a Unix socket, persisted routing and rack updates, reads and writes with an existing configuration, and preset rollback. The C++ DSP test, React production build, and HTTP checks for all six React views also passed. On Linux x86-64, a JACK dummy session with the native engine reported eight muted channels, accepted a gain change, and retained that gain while the Rust API process was restarted.

Emulated Linux ARM64 built and ran the release binary. All three Rust tests passed on ARM64, along with the HTTP, WebSocket and React smoke checks. The same release also passed the JACK dummy smoke test with the ARM64 C++ engine, including a gain change, serving the React mixer view and keeping the engine state through an API restart. The Rust migration has not yet been deployed to or tested on a physical Raspberry Pi.

## ARM64 smoke test (2026-11-30)

The existing DSP test passed on a Raspberry Pi 5 running Debian 13 and kernel `6.18.65-v8-16k+`. Before the API migration, the native engine, ASP.NET Core API and Vite frontend built with JACK 1.9.22, .NET SDK 8.0.428 and Node.js 20.19.2.

To reproduce, build as above and start a non-realtime JACK dummy server with `jackd -r -n klangkern-smoke -d dummy -r 48000 -p 256`. Set `JACK_DEFAULT_SERVER=klangkern-smoke` in the engine terminal and start the API on loopback. Verify the mixer HTML at `/` and check `/api/status` for eight muted channels, zero peaks, 48 kHz and a 256-frame buffer. Use `jack_lsp -c` with the same server name to check for eight engine inputs, eight outputs and no connections. Set channel 1 gain to 0.25, unmute and remute it on the dummy server, and verify each change via status. Gain 3 must return HTTP 400. Once the engine exits, status must return HTTP 503.

All checks passed with zero XRUNs reported during the short run. JACK reported a memory-lock warning. Physical audio, realtime scheduling, browser interaction and MIDI remain unverified.

## Next
1. Confirm HAT duplex + MIDI with diagnostics; measure XRUNs and latency.
2. Add Carla native backend (GPL-2.0-or-later; review licensing for distribution), JACK multi-client routing and ARM64 LV2/VST3 discovery. See https://github.com/falkTX/Carla. Scan plugins out of process; do not allow arbitrary binary uploads without authentication and isolation.
3. Add MIDI routing/learn, parameter metadata, preset persistence and graph editor.
4. Add systemd, authentication, safe recovery, installer and flashable image.

## VST3 ARM64 host probe

The optional probe loads a native Linux ARM64 VST3 in a separate Bubblewrap process. `--scan` writes one Protobuf catalog frame per discovered effect class using `protocol/vst3_worker.proto`. The sandbox has no JACK devices, host home directory or network. ADelay is an open-source delay example from Steinberg's MIT-licensed VST3 SDK. On the Pi 5, SDK tag `v3.8.0_build_66` built the ADelay bundle and the probe verified stereo impulses at two delay settings.

On the Pi, use CMake 3.25+, a C++17 compiler, Git, Binutils, Bubblewrap with user namespaces enabled, `protobuf-compiler`, `libprotobuf-dev` and `python3-protobuf`. Keep the generated `vst3_worker_pb2.py` next to the probe executable so the launcher can decode scan results.

```sh
git clone --branch v3.8.0_build_66 --recurse-submodules \
  https://github.com/steinbergmedia/vst3sdk.git /tmp/kk-vst3-sdk
cmake -S /tmp/kk-vst3-sdk -B /tmp/kk-vst3-examples -DCMAKE_BUILD_TYPE=Release \
  -DSMTG_ENABLE_VSTGUI_SUPPORT=OFF -DSMTG_ENABLE_VST3_HOSTING_EXAMPLES=OFF \
  -DSMTG_CREATE_PLUGIN_LINK=OFF -DSMTG_RUN_VST_VALIDATOR=OFF
cmake --build /tmp/kk-vst3-examples --target adelay -j2
cmake -S engine/vst3 -B /tmp/kk-vst3-probe -DCMAKE_BUILD_TYPE=Release \
  -DKLANGKERN_VST3_SDK=/tmp/kk-vst3-sdk
cmake --build /tmp/kk-vst3-probe -j2
bash scripts/probe-vst3.sh /tmp/kk-vst3-probe/klangkern-vst3-probe \
  /tmp/kk-vst3-examples/VST3/Release/adelay.vst3 ADelay --verify-delay Delay
```

The command reports `DELAY_OK` on stderr for 240 and 480 samples of delay at 48 kHz. The catalog frame on stdout includes the VST3 class ID, Delay (0–1 sec) and Bypass. No plugin binaries are needed in the repository.

The executable has a development `--jack` mode for a private JACK server. It registers one disconnected stereo client named `klangkern_vst3` and sends a `Reply.plugin` frame followed by `Reply.ready_client`. Send a framed `Command.set_parameter` with a catalog parameter ID and a normalized value (0–1), then read `Reply.ok` or `Reply.error`. `Command.quit` or EOF ends the worker. Each scan or JACK control frame uses a four-byte unsigned big-endian size followed by up to 256 KiB of Protobuf data. The production `--stream` mode uses fixed binary audio blocks. Use an isolated JACK environment for plugin tests. The offline wrapper deliberately has no access to the live JACK server.

Put operator-installed `.vst3` bundles in a dedicated directory on the Pi. Once the API is configured with a VST3 worker, choose the directory under **Settings → VST3** and select **Save & rescan**. The app saves the path in `audio-config.json` and reloads audio with outputs muted. Saving the same folder rescans it after you add or remove a plugin. If no folder has been saved, the supervisor uses `KLANGKERN_VST3_DIRECTORY` or defaults to `~/.klangkern/vst3`.

Use **Settings → Manage VST3 plug-ins** to open the catalog and installed bundles. Upload a Windows x64 or Linux ARM64 VST3 binary or a ZIP with one VST3 bundle, up to 64 MiB. The Pi checks the package and scans it in isolation before installing it. Removing a bundle requires confirmation and is blocked while a rack or preset uses it. Removed bundles are archived under `~/.klangkern/.vst3-removed`. **Rescan catalog** applies library changes to Effects and restarts audio with outputs muted. Plug-in management is available through the existing private LAN web interface.

```sh
KLANGKERN_AUDIO_ENGINE=engine/build/klangkern \
KLANGKERN_VST3_WORKER=/tmp/kk-vst3-probe/klangkern-vst3-probe \
KLANGKERN_VST3_DIRECTORY="$HOME/.klangkern/vst3" \
  api/target/release/klangkern-api
```

The probe uses `bwrap` from `PATH` by default. Set `KLANGKERN_BWRAP` to its absolute executable path when installed elsewhere. The Rust supervisor decodes worker catalog messages directly. The Python test tools can generate their bindings with `-DKLANGKERN_VST3_TEST_BINDINGS=ON`.

In **Effects**, select **VST3** as the effect type and choose a plugin from **Add effect**. The scanner reads class and parameter IDs, labels, defaults, steps and audio bus names inside Bubblewrap. The rack stores normalized parameter values and uses a stable class-derived ID for patch persistence. It accepts native ARM64 VST3 effects with one symmetric mono or stereo input/output bus and up to 32 editable parameters. The patchbay labels these bus jacks with the plugin's names when available. The native Linux catalog supports up to eight plug-in classes and the experimental Windows catalog up to sixteen. Both support up to eight isolated instances per class. All effects share the rack's 64 slots. Native Linux and Windows VST3 audio workers start when their effect is added to the rack and stop when it is removed. Deploy the Rust API and native engine together for this transport. Incompatible plugins can be inspected in `~/.klangkern/vst3.log`.

Each assigned VST3 stage adds two JACK periods of transport latency. The worker also reports the plug-in's own processing latency in samples, up to 16,384 samples per effect. The rack delays the dry signal and aligns paths that join in the effects patchbay, including the left and right inputs of a stereo VST3. Older workers report zero additional latency. A missing wet block falls back to the time-aligned dry signal at full level. Clearing an effect's checkbox or selecting its host bypass also passes dry audio while preserving the cables, parameter values and known stage latency. A saved slot whose plugin is missing keeps its parameters and cables.

The engine reserves latency history per source based on the active routes, current JACK buffer size, and latency reported by the plug-ins. The control thread prepares changed buffers and releases old buffers after JACK adopts the update. The Rust supervisor opens a private Unix socket for worker requests. Each loaded VST3 gets one transport and worker process, and removing the effect releases both. How many effects can process audio together depends on their CPU cost, routing and the JACK buffer size.

The ARM64 integration test used JACK dummy at 48 kHz with 128-frame periods and patched IN 3 → ADelay → Trim → OUT 1. An impulse arrived after 496 samples at the 240-sample setting and after 736 samples at the 480-sample setting when changed through the API. After terminating the worker, enabling Bypass passed the impulse directly. The effect cables and parameters were restored with all outputs muted after restarting the launcher.

The same test discovered ADelay and AGain Sample Accurate from one folder and switched between them via the rack API. With AGain at 50%, the output impulse was half the input amplitude and arrived after the two 128-frame transport periods. The live Pi uses `~/.klangkern/vst3`.

The multi-instance test chained ADelay → AGain and measured 752 samples with a 240-sample delay. Two ADelay instances with independent 240- and 480-sample settings measured 1232 samples together, including four 128-frame transport periods. At the time, the limit was two instances of the same class. Both instances were restored after restart with outputs muted.

### Optional Windows VST3 support

On a Pi with the experimental Windows runtime configured, use **Settings → VST3 → Windows VST3** to enable or disable it. The preference is stored on the Pi and applies across presets. Turning it off stops the Wine editor host and Windows DSP workers, skips Windows scanning, and hides detected Windows plug-ins in the picker, rack, patchbay and editor list. Saved slots, cables and parameter values are retained. The audio session restarts with all outputs muted when the setting changes. An existing Windows installation remains enabled until switched off. On an installation without a configured Windows runtime, the switch is off.

The Windows worker runs out of process on ARM64 Linux with a 4 KiB page kernel. It needs native Box64, its x86-64 guest libraries, portable x86-64 Wine, and the MinGW-built Klangkern Windows VST3 worker. It loads Windows x86-64 VST3 bundles. Standalone VST2 DLLs are outside the rack integration. A Windows editor also needs the X11 preview stack below. See the [Windows VST3 requirements and validation notes](docs/hardware/WINDOWS_VST_EXPERIMENT.md#requirements-for-a-klangkern-os-image) for packaging the runtime in a future Klangkern OS image.

### Experimental X11 editor preview

The preview opens an independent VST3 editor instance. Mouse and touch gestures reach that editor, and normalized parameter edits are applied through the rack API. The live rack uses its own DSP workers. Use a plug-in with a native ARM64 X11 editor. Changes that a plug-in keeps in private state outside its exposed parameters stay in the editor instance.

Build the VST3 probe with `-DKLANGKERN_VST3_EDITOR=ON` and install the X11 development headers, Xvfb, xauth and X11 utilities. With the Rust API and React bundle built, run the preview on a separate loopback port using an unused X display number.

```sh
KLANGKERN_API_PORT=15081 bash scripts/start-vst3-editor-preview.sh \
  :99 /path/to/klangkern-vst3-probe /path/to/Effect.vst3 CLASS_ID \
  api/target/release/klangkern-api
```

Open **Effects** in the web app while the preview API is running, and use the icon in the top-right corner of a VST3 rack card to toggle its preview. The UI matches previews by VST3 class ID and occurrence in the rack. Use the 32-character class ID from the VST3 catalog when launching each editor. The launcher creates a private Xvfb server and gives the sandboxed editor access only to that display. The Rust API opens the capture connection for a same-origin WebSocket. When running the preview API on a separate port, route `/api/effects/editor/ws` to it from the web app's LAN reverse proxy and preserve the original Host and Origin headers. XDamage and XFixes identify dirty rectangles, and the API compares their pixels with the previous image before sending binary WebSocket patches to the canvas. A new viewer or window resize receives a full image.

To preview more effects, append a `:DISPLAY BUNDLE CLASS_ID` triple per effect after the API executable. The launcher accepts up to sixteen entries across both catalogs. Give each editor a different unused display in per-display mode. The launcher warms up native Linux editors at startup and pauses them until their view opens. In per-display mode, the experimental Windows preview starts its editor on the first request and keeps the last opened Windows editor paused between views. Opening a different Windows editor stops the previous Wine sandbox and releases its Xvfb server. Closing the shared WebSocket stops capture. The separate DSP workers continue processing audio.

Pass `--shared-display` before the first display to put Linux and Windows editor windows on a single private Xvfb screen. The first display number is used for that screen. Each visible editor occupies its own tile and sends changed pixels to its own canvas. Windows editors share one Wine process and can stay open together. The host keeps the most recently closed editor hidden so reopening it can reuse the same window and plug-in instance. Closing a different editor releases the previous hidden instance. Use shared mode with trusted plug-ins because X11 clients share access to that display and Windows editors run in the same Wine sandbox. Put Windows bundles directly in the configured plug-in directory. Audio workers retain their independent sandboxes.

With Xvfb, xauth, Python Xlib and websocket-client installed, run the preview transport regression test against a built Linux API:

```sh
xvfb-run -n 99 -s '-screen 0 640x480x24' \
  python3 api/tests/editor_preview_contract.py api/target/release/klangkern-api
```
