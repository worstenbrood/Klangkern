# KLANGKERN — 0.4.6

Klangkern is an 8-input, 8-output audio mixer and effects host for Raspberry Pi 5. It combines a native JACK engine, a Rust control API and a browser-based mixer with built-in effects and optional VST3 hosting.

## Quick start on Raspberry Pi 5

### Write the USB image

1. Get the Klangkern Raspberry Pi 5 `.img.xz` and its SHA-256 checksum from your image provider, or [build the LAN image](os/README.md#build-the-complete-lan-image). Verify the checksum before writing.
2. Open Raspberry Pi Imager and select **Raspberry Pi 5**. If the image comes with a `.rpi-imager-manifest`, open it in Imager and select **Klangkern OS**. If you only have the image, select **Use custom** and choose the `.img.xz` directly.
3. Select a spare USB drive under **Storage**. Writing erases the selected drive. For Wi-Fi, enter your network name, password and country under **OS Customisation**. If **Use custom** skips that screen, open the matching manifest or use Ethernet for the first boot.
4. Select **Write**, wait for verification, then eject the drive. Plug it into the powered-off Pi and start it. If the Pi boots from an existing microSD card instead, power it off and temporarily remove the card.
5. Find the Pi’s IPv4 address in your router’s device list and open `http://<pi-ip>/` from a device on the same trusted LAN. SSH is optional. In **Settings**, confirm the audio device. For the first sound check, assign and route one channel in the **Mixer patchbay**, lower the speaker volume and unmute only that output.

See the [Raspberry Pi Imager guide](https://www.raspberrypi.com/documentation/computers/imager.html#write-an-image) for the writing and customisation screens.

### Add your first VST3 effect

1. Get a **Linux ARM64** VST3 effect from a trusted source. Upload a standalone `.vst3` binary or ZIP the entire `.vst3` bundle, keeping its `Contents/aarch64-linux/` directory intact. Use one bundle per ZIP. The upload limit is 64 MiB.
2. Open **Settings → VST3 → Manage VST3 plug-ins**, choose the file and select **Upload & scan**. Once installation succeeds, select **Rescan catalog** in the same window and wait for the background scan to finish. JACK and the engine keep running during this rescan.
3. Open **Effects**, select **VST3** in the first selector, then pick the plug-in under **Add effect**. Use the **Effects patchbay** to route an input through the effect to an output. Use the rack parameters or open the native preview if the plug-in provides a compatible editor.

Windows x64 VST3 support is experimental. Use an image with the Wine and Box64 runtime, enable **Windows VST3** in Settings if needed, and keep `Contents/x86_64-win/` intact when zipping a bundle. On a fresh image, Windows plug-ins can take several minutes to appear while Wine prepares its runtime and the catalog is rescanned. See [runtime requirements](docs/hardware/WINDOWS_VST_EXPERIMENT.md#requirements-for-a-klangkern-os-image).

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

The view button on a VST3 slot switches between Klangkern's parameter controls and the plug-in's own editor. The browser remembers this choice for each effect and audio device. The rack's Dry/Wet control stays available in either view.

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

## Run on a Raspberry Pi 5

The target is Raspberry Pi OS Lite 64-bit with JACK and ALSA. The [minimal OS guide](os/README.md) covers the 4 KiB kernel, systemd services, USB image staging and optional plug-in runtimes.

1. For the appliance, enable the Klangkern systemd service. The API listens on `127.0.0.1:5080`. The optional `--lan-web` profile serves the web interface on port 80 for private IPv4 clients. Open `http://<pi-ip>/` on a trusted LAN. Use an SSH tunnel to port 5080 with the loopback-only profile.
2. Open **Settings**, select the ALSA device, sample rate, PCM bit depth and buffer size, then save. The API restarts JACK and the engine for audio format changes and reports the negotiated format and channel counts.
3. Assign physical ports and connect virtual cables in the **Mixer patchbay**. Outputs start muted. Keep speaker volume low and unmute only the channels you intend to use.

The Raspiaudio 8xIN+8xOUT board uses the `hifiberry-dac8x` overlay on the reference Pi. Its I²S input uses GPIO22, which is also the PiMIDI reset pin. With that stack, `sel=2` changes the PiMIDI address and Data Ready pin, while reset stays on GPIO22. See the [OS hardware notes](os/README.md#4-kib-kernel-and-hats) and [Blokas pin specification](https://blokas.io/pimidi/docs/specs/#gpio-pins-used).

## Routing and presets

- **Mixer** pairs adjacent channels in stereo mode and keeps individual L/R meters and hardware port assignments. Double-click or double-tap a fader or rotary to reset it. On desktop, scroll over a selected rotary to adjust it.
- **Effects** lets you route inputs through a chain of effects or feed the same source to several destinations. Several cables may feed an effect input. The engine rejects feedback cycles and briefly fades affected outputs during virtual cable changes. Double-click a cable to unplug it.
- Reordering a rack slot keeps its color and cables attached. **Settings → Effects rack** sets the loaded-slot limit between 1 and 64, including bypassed slots. The default is 8.
- **Dry/Wet** runs from −1 (dry) through 0 (equal mix) to +1 (wet). The engine compensates for VST3 transport and reported plug-in latency when mixing dry and wet signals and when paths rejoin.
- **Presets** can save audio settings, mixer state and effects independently. Mixer state includes gain, EQ, faders, mute, solo, routing and the stereo view preference. Effects state includes the rack, bypass, parameter values, Dry/Wet, colors and cables. Loading mixer state restores the saved mute and solo settings.

## VST3 plug-ins

Build or deploy the optional native VST3 worker to use Linux ARM64 plug-ins. Windows x64 VST3 support is experimental and requires the optional Wine and Box64 profile, a 4 KiB kernel and the Klangkern Windows worker. Enable it under **Settings → VST3**. The [Windows runtime requirements](docs/hardware/WINDOWS_VST_EXPERIMENT.md#requirements-for-a-klangkern-os-image) describe the supported package layout and tested configurations.

Open **Settings → VST3 → Manage VST3 plug-ins** to list or remove installed bundles and upload a `.vst3` binary or ZIP containing one bundle. The upload limit is 64 MiB. The API validates the package and scans it in an isolated process before installing it. A bundle in use by a rack or preset cannot be removed. **Rescan catalog** scans the current folder in the background and publishes the catalog without restarting JACK or the engine. Plug-ins are executable code. Keep the LAN profile on a trusted network.

The optional native editor preview uses Xvfb and sends changed screen regions over a WebSocket. The browser forwards pointer input and exposed parameter changes between the editor and rack. DSP runs in separate workers. Build with `-DKLANGKERN_VST3_EDITOR=ON` and follow the [preview service setup](os/README.md#application-and-systemd). Native editor support depends on the individual plug-in.

## Build from source

On a Debian-based Linux build host, install a stable Rust toolchain from [rustup](https://rustup.rs/), Node.js 22 with npm, and the native dependencies below. Use ARM64 builds for the Pi.

```sh
sudo apt install build-essential cmake pkg-config jackd2 libjack-jackd2-dev \
  alsa-utils protobuf-compiler libprotobuf-dev

cmake -S engine -B engine/build -DCMAKE_BUILD_TYPE=Release
cmake --build engine/build -j4
npm --prefix web install
npm --prefix web run build
cargo build --locked --release --manifest-path api/Cargo.toml
```

From the repository root, start the API with engine supervision enabled. It starts JACK and the engine after you configure an audio device.

```sh
KLANGKERN_AUDIO_ENGINE="$PWD/engine/build/klangkern" \
KLANGKERN_WEB_ROOT="$PWD/web/dist" \
  ./api/target/release/klangkern-api
```

For an independently managed JACK session, start the engine yourself and omit `KLANGKERN_AUDIO_ENGINE` from the API environment. Set `KLANGKERN_SOCKET` on the API to match the engine's socket path. Run only one JACK server per physical device.

The web header shows the version from `web/package.json` and the commit used for the build. For a source export, set `KLANGKERN_GIT_COMMIT` to the exported commit hash.

### Build the optional Linux VST3 worker

Use Bubblewrap with user namespaces enabled. For a native editor build, also install the X11 development headers, Xvfb, xauth and X11 utilities.

```sh
git clone --branch v3.8.0_build_66 --recurse-submodules \
  https://github.com/steinbergmedia/vst3sdk.git /tmp/kk-vst3-sdk
cmake -S engine/vst3 -B engine/vst3/build -DCMAKE_BUILD_TYPE=Release \
  -DKLANGKERN_VST3_SDK=/tmp/kk-vst3-sdk
cmake --build engine/vst3/build -j2
```

Set `KLANGKERN_VST3_WORKER` to the resulting `klangkern-vst3-probe` when starting the API. Set `KLANGKERN_VST3_SCRIPTS` to the repository's `scripts` directory if starting it outside the repository. The Rust supervisor reads scan results directly. Python bindings are available for the test tools through `-DKLANGKERN_VST3_TEST_BINDINGS=ON`.

## Test without audio hardware

Run the DSP tests and the Rust API tests on Linux.

```sh
g++ -std=c++17 engine/tests/engine_tests.cpp -o /tmp/kk-engine-tests
/tmp/kk-engine-tests
cargo test --locked --manifest-path api/Cargo.toml
```

Use a temporary home and a missing engine socket for the offline HTTP and WebSocket contract test. Run the second command group in another terminal once the API is listening.

```sh
test_home=$(mktemp -d)
HOME="$test_home" KLANGKERN_API_PORT=15081 \
  KLANGKERN_SOCKET="$test_home/missing.sock" ./api/target/release/klangkern-api
```

```sh
python3 api/tests/offline_contract.py http://127.0.0.1:15081 --web
```

Omit `--web` if you have no built frontend. Use a named JACK dummy server with a separate home and API port for engine integration tests.

To check a live VST3 rescan, build the test signal source and run the integration test with native ADelay and Dragonfly Hall Reverb bundles. The test starts its own JACK dummy server and verifies that the rack, audio and XRUN counter survive adding and removing a catalog entry.

```sh
c++ -std=c++17 -O2 api/tests/live_vst3_signal.cpp -o /tmp/kk-rescan-signal \
  $(pkg-config --cflags --libs jack)
python3 api/tests/live_vst3_rescan.py \
  --api api/target/release/klangkern-api --engine engine/build/klangkern \
  --signal /tmp/kk-rescan-signal --worker engine/vst3/build/klangkern-vst3-probe \
  --scripts scripts --initial /path/to/adelay.vst3 \
  --added /path/to/DragonflyHallReverb.vst3 --log-dir /tmp/kk-rescan-logs
```

## Architecture

The C++ engine handles real-time audio and routing. The Rust API supervises JACK, the engine and plug-in workers, and communicates with the engine through a Unix socket using [Protobuf](protocol/control.proto). The React frontend talks to the API over HTTP and WebSockets. The **Status** view subscribes to worker statistics only while it is open. See the [architecture notes](docs/ARCHITECTURE.md).
