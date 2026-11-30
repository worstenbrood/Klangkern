# KLANGKERN — 0.1.0

First hardware bring-up milestone: native JACK 8×8 direct monitoring, per-channel gain/mute/peak, Unix socket control, ASP.NET Core 8 REST API, React mixer. Not yet a VST host. All channels boot muted. Gain is linear (0–2). No limiter: use low amplifier volume and avoid feedback loops. No network authentication yet; bind to loopback and use SSH forwarding only.

## Target

The mixer has independent gain (0–2×) and volume (0–100%) per channel. Volume starts at unity, mute is on and solo is off. If any channels are soloed, only those channels pass audio, subject to each channel's mute. Gain, volume, mute and solo changes ramp across one audio block.

In launcher-managed sessions, changing a virtual mixer cable saves the mixer patchbay for the active audio device in `audio-config.json`, including disconnected outputs. It is restored before audio processing starts. Mixer routing is stored under the named `mixer` patchbay, separately from physical JACK ports and any future effects patchbays.

In **Effects**, add up to eight mono Saturation or Trim instances and set their parameters and bypass. Use the patch icon to open the effects patchbay. The input jacks are at the top, effect rows are in the middle, and the output jacks and mute controls are at the bottom. Drag from a source to a destination, or click the two jacks in sequence. Several cables can feed an effect IN. The engine sums the signals before processing, for example IN 1 + IN 3 → Saturation → Trim → OUT 1. A source may feed several destinations, and each mixer output takes one source. Double-click a cable to unplug it individually, or use the unplug icon to clear an effect IN. The engine rejects feedback cycles. Mute affected outputs before changing a cable. Choose **Mixer** on an output to restore its mixer route or **Off** to unplug it.

The launcher saves the rack, parameters and cables per audio device under `patchbays.<device>.effectRack` in `audio-config.json`. Saved racks start with outputs muted. Existing per-output Saturation settings still apply to outputs using their mixer route. The VST category requires a native Linux ARM64 plugin host and is currently disabled.

The engine publishes its built-in plugin catalog in `effectPlugins` through `GET /api/status` and the status WebSocket. Each definition has a stable ID, display name and ordered parameter list with IDs, names, types, limits, defaults, steps and units. The rack renders numeric parameters as rotary knobs and boolean parameters as toggles. The engine validates parameter counts and values against the same definitions it uses for DSP. The launcher converts older single-value records, including the old Trim scale, on load.

Each output has a native three-band EQ before its fader, with fixed splits at 250 Hz and 2.5 kHz and up to ±12 dB per band. The bands start at 0 dB. The OUT meter measures the resulting signal after EQ, fader, mute and solo.

The browser receives mixer status over `/api/status/ws`. While clients are connected, the API reads one shared snapshot from the engine up to ten times per second over the Unix socket. The browser reconnects if the WebSocket closes. HTTP `GET /api/status` remains available for diagnostics.

The patchbay lets each muted output select an input (1–8) or disconnect its source (0). An input can feed several outputs. Input gain applies to every route from that input. IN meters show the peak after input gain and before output volume, mute and solo. Routes reset to 1:1 when the engine starts, all outputs start muted, and physical JACK connections are made separately.
Raspberry Pi OS Lite 64-bit, Pi 5, PiMIDI and Raspiaudio 8xIN8xOUT. Install the vendor drivers for your exact OS/kernel first, following https://blokas.io/pimidi/ and https://raspiaudio.com/product/8xin8xout/. No device-tree overlays are assumed by this project. Check coexistence before proceeding.

## Build
Install an ARM64 .NET 8 SDK from Microsoft's official distribution and Node.js 22 (with npm). Verify `dotnet --list-sdks`, `node --version`.

```sh
sudo apt update
sudo apt install build-essential cmake pkg-config jackd2 libjack-jackd2-dev alsa-utils
bash scripts/diagnose.sh
cmake -S engine -B engine/build -DCMAKE_BUILD_TYPE=Release
cmake --build engine/build -j4
(cd web && npm install && npm run build)
mkdir -p api/wwwroot
cp -a web/dist/. api/wwwroot/
dotnet build api
```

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
ASPNETCORE_URLS=http://127.0.0.1:5080 dotnet run --project api --no-launch-profile
```
Verify `curl http://127.0.0.1:5080/api/status` and `jack_lsp -tp`. Ports are deliberately NOT auto-connected. With speakers turned down, connect only a known safe input/output pair (substitute actual JACK port names):
```sh
jack_connect system:capture_1 klangkern:in_1
jack_connect klangkern:out_1 system:playback_1
curl -X PUT http://127.0.0.1:5080/api/channels/1/gain -H 'Content-Type: application/json' -d '{"value":0.1}'
curl -X PUT http://127.0.0.1:5080/api/channels/1/mute -H 'Content-Type: application/json' -d '{"value":false}'
```
From workstation: `ssh -L 5080:127.0.0.1:5080 USER@PI_IP` then browse http://localhost:5080. Keep terminal open. Never expose API directly to untrusted networks.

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

### Choose the ALSA device in Settings

For app-managed device selection, start the API as above and run `python3 scripts/audio-launcher.py --engine engine/build/klangkern` instead of launching JACK and the engine manually. Stop any existing JACK session using the same hardware before starting the launcher. The API and launcher use the same Unix socket path. If you override it, pass `--socket` and set `KLANGKERN_SOCKET` to the same value.

Choose a sound card, sample rate, PCM bit depth and buffer size under **Settings**, then select **Save**. The Pi stores these settings and each card's hardware routes together in `~/.klangkern/audio-config.json`. The launcher applies changes by reopening JACK and the engine while the API and browser stay open. Audio is briefly interrupted, and the mixer updates over WebSocket with the actual audio format and channel counts. Default settings are 48 kHz, Auto PCM and 256 frames with three periods. Explicit 16-bit and 32-bit choices are checked against the negotiated ALSA PCM format. A failed change reports an error and attempts to return to the last working settings. A card without a saved patch starts disconnected, and all outputs start muted after a switch.

## Validation

The mixer validates each input or output control against the corresponding physical JACK port count for the active card, up to the engine's eight-channel capacity per direction. A mixer route additionally validates its source against the input count. Source 0 disconnects the route.

For the multi-input rack check on JACK dummy, also feed a constant 0.125 into IN 1 and patch it to the same Saturation IN as IN 3. With Drive 3 and Trim at 0.5×, both routed outputs should peak near 0.353. Removing only IN 1 returns the peak to 0.286. This passed on the ARM64 Pi, along with restoring both cables after a restart and loading an older single-input rack.

`g++ -std=c++17 engine/test.cpp -o /tmp/kk-test && /tmp/kk-test` covers rack chain resolution, fan-out, bypass, missing slots and cycle rejection. For an integration check, use a named JACK dummy server and a separate launcher home and API port. Send a constant 0.25 JACK signal into IN 3, patch Saturation (Drive 3) → Trim (Gain 0.5×) to OUT 1 and OUT 2, then unmute both dummy outputs. `/api/status` should report about 0.286 peak on both, or 0.571 when Trim is bypassed. Repatching while either output plays and patching a feedback cycle must return HTTP 409. Restart the launcher and confirm the same rack and cables appear with all outputs muted. These checks passed on the ARM64 Pi with JACK dummy.
`g++ -std=c++17 engine/test.cpp -o /tmp/kk-test && /tmp/kk-test` passed in generation environment. Shell syntax and Vite config syntax checked. Full native build, .NET build, npm install and Pi hardware tests not performed here (SDK/JACK headers/dependencies unavailable). No systemd services or image provided yet. Peak is latest audio block, not held peak; gain/mute changes not smoothed yet, may click. UI polls rather than using SignalR. No state persistence yet. Socket control is serial and intended for trusted same-user API.

## ARM64 smoke test (2026-11-30)

The existing DSP test passed on a Raspberry Pi 5 running Debian 13 and kernel `6.18.65-v8-16k+`. The native engine, ASP.NET Core API and Vite frontend built with JACK 1.9.22, .NET SDK 8.0.428 and Node.js 20.19.2.

To reproduce, build as above and start a non-realtime JACK dummy server with `jackd -r -n klangkern-smoke -d dummy -r 48000 -p 256`. Set `JACK_DEFAULT_SERVER=klangkern-smoke` in the engine terminal and start the API on loopback. Verify the mixer HTML at `/` and check `/api/status` for eight muted channels, zero peaks, 48 kHz and a 256-frame buffer. Use `jack_lsp -c` with the same server name to check for eight engine inputs, eight outputs and no connections. Set channel 1 gain to 0.25, unmute and remute it on the dummy server, and verify each change via status. Gain 3 must return HTTP 400. Once the engine exits, status must return HTTP 503.

All checks passed with zero XRUNs reported during the short run. JACK reported a memory-lock warning. Physical audio, realtime scheduling, browser interaction and MIDI remain unverified.

## Next
1. Confirm HAT duplex + MIDI with diagnostics; measure XRUNs and latency.
2. Add Carla native backend (GPL-2.0-or-later; review licensing for distribution), JACK multi-client routing and ARM64 LV2/VST3 discovery. See https://github.com/falkTX/Carla. Scan plugins out of process; do not allow arbitrary binary uploads without authentication and isolation.
3. Add MIDI routing/learn, parameter metadata, preset persistence and graph editor.
4. Add systemd, authentication, safe recovery, installer and flashable image.

## Codex handover
Start with [CODEX_START.md](CODEX_START.md) and [AGENTS.md](AGENTS.md). Additional architecture, milestones, measurements, original photos and both concept renders are under `docs/`. The software in this handover is the existing 0.1.0 prototype, not a new feature release.
