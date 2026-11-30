# KLANGKERN — 0.1.0

First hardware bring-up milestone: native JACK 8×8 direct monitoring, per-channel gain/mute/peak, Unix socket control, ASP.NET Core 8 REST API, React mixer. Not yet a VST host. All channels boot muted. Gain is linear (0–2). No limiter: use low amplifier volume and avoid feedback loops. No network authentication yet; bind to loopback and use SSH forwarding only.

## Target

The mixer has independent gain (0–2×) and volume (0–100%) per channel. Volume starts at unity, mute is on and solo is off. If any channels are soloed, only those channels pass audio, subject to each channel's mute. Gain, volume, mute and solo changes ramp across one audio block.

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

The patchbay lets each mixer IN and OUT jack select a physical audio port exposed by the active JACK server, or **Off**. Mute an output before changing its hardware port. Mute all outputs fed by an input before changing that input's hardware port. Changes apply to the current JACK session. To opt in to one-to-one output connections at every engine start, run `install -d -m 700 ~/.klangkern && touch ~/.klangkern/connect-physical-outputs` as the engine user. The engine connects the outputs while they are muted. New installations start with this option off. Remove the marker file to disable it on the next engine start.

With the speaker volume turned down, verify via `/api/status` that all eight outputs are muted and their output peaks are zero. Confirm the port names with `jack_lsp -p`, then run this in the same JACK session:

```sh
for channel in 1 2 3 4 5 6 7 8; do
  jack_connect "klangkern:out_${channel}" "system:playback_${channel}" || break
done
jack_lsp -c
```

Check that each `klangkern:out_N` is connected to its matching `system:playback_N`. Leave the outputs muted until you are ready to test at low volume.

## Validation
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
