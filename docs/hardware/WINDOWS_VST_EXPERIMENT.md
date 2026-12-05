# Windows VST on ARM64

The experiment runs a Windows x64 probe out of process through Wine. On ARM64,
Hangover supplies Wine and FEX translates instructions from x86-64 to ARM64.
The probe loads a Windows PE module, finds the VST3 factory, instantiates one
effect class and processes a synthetic stereo impulse. For a VST2 DLL it
checks that the module loads and exports `VSTPluginMain`.

The probe runs in its own Bubblewrap namespace with a private Xvfb display
and Wine prefix. It has no network or access to JACK, physical audio devices
or the live rack configuration.

## Reproduce the Pi experiment

- Use the `v3.8.0_build_66` tag of the
  [Steinberg VST3 SDK](https://github.com/steinbergmedia/vst3sdk), including
  its `pluginterfaces` submodule.
- Extract the Wine and ARM64EC FEX Debian packages from the
  [Hangover 11.16 release](https://github.com/AndreRH/hangover/releases/tag/hangover-11.16)
  into a test directory with `dpkg-deb -x`. Both packages go into the same
  directory. Use the Debian 13 ARM64 archive for Raspberry Pi OS Trixie.
- Extract the Win64 3BandEQ module from the
  [DPF Plugins v1.7 release](https://github.com/DISTRHO/DPF-Plugins/releases/tag/v1.7).
  Use the file in `3BandEQ.vst3/Contents/x86_64-win/` for the audio test.
  The separate `3BandEQ-vst.dll` is the VST2 fixture.

```sh
x86_64-w64-mingw32-g++ -std=c++20 -DRELEASE=1 -O2 -static -municode \
  -I "$VST3_SDK" scripts/experiments/windows-vst3-probe.cpp -o probe.exe
mkdir -p wine-state
bash scripts/experiments/run-windows-vst-probe.sh \
  "$HANGOVER_ROOT/usr" probe.exe "$WINDOWS_VST_MODULE" wine-state
```

The Pi 5 reported `aarch64` and a page size of 16384 bytes. Hangover 11.16
started FEX, warned about the page size and exited with code 29. With Wine
exception logging enabled, it reported `c000001d` (illegal instruction).
A minimal Windows x64 console program also exited with code 29 before doing
any plugin work. See the [Hangover page-size notes](https://github.com/AndreRH/hangover/wiki/Page-Size).

The alternative is x86-64 Wine under the
[Box64 16 KiB preview](https://box86.org/2026/08/preview-of-next-box64-improved-non-4k-pagesize-handling/).
To exercise it, use a portable x86-64 Wine directory as the first argument
and set `KLANGKERN_BOX64` to the ARM64 Box64 binary. Set
`KLANGKERN_BOX64_LIBS` to a directory of guest x86-64 libraries containing
`libgcc_s.so.1`, `libstdc++.so.6` and `libunwind.so.8`.
On the Pi, Box64 tag `v0.4.5-1` (commit `e99ca51`) started the portable
Wine 11.16 amd64 WoW64 build and its wineserver. Wineboot did not finish in
90 seconds, so neither plugin reached the probe on this runtime.

The same probe and DPF modules passed a control test on x86-64 in a Debian
Trixie container with Wine 10.0 and networking disabled. The VST3 processed
128 stereo frames at 48 kHz with first outputs of `0.25` and `-0.25`.
The VST2 DLL loaded and exposed its entry point. The probe did not call the
VST2 entry point or process VST2 audio.

The standalone probe only checks the module and one audio block. The isolated
rack test below covers persistent streaming and preview input. Realtime
timing and normal rack discovery remain to be tested before deployment.

## Physical Pi test with 4 KiB pages

The same Pi 5 booted from a separate USB stick with Raspberry Pi's
`kernel8.img` (`6.18.65-v8+`). The test verified `getconf PAGESIZE` returned
4096. The HiFiBerry DAC8x/ADC8x was visible to ALSA. JACK opened eight capture
and eight playback ports at 48 kHz, with 1024 frames per period and three
periods. No JACK patch connections were made.

Hangover 11.16 still exited with `c000001d` for both a minimal Windows x64
console program and the VST3 probe. Box64 `v0.4.5-1` with portable x86-64 Wine
11.16 WoW64 passed both probe modes with JACK running. 3 Band EQ processed
128 stereo frames at 48 kHz and returned `0.25` and `-0.25` as its first
outputs. The VST2 DLL loaded and exposed `VSTPluginMain`. The JACK log contained
no XRUNs during this smoke test. This measured coexistence with JACK while
processing a synthetic block outside the rack.

## Windows editor and isolated rack

The MinGW build in `engine/vst3/windows` reuses the Linux worker's scan
and streaming code. A Win32 window hosts the editor through Wine on a
private Xvfb display. A blocking reader wakes the editor when rack parameter
updates arrive, and VST controller calls stay on the Win32 UI thread. The
reader posts a window message so the UI can stay blocked in `GetMessageW`
between events. On the Pi, a six-second idle MVerb preview used about 106%
of one CPU core in the editor and wineserver with the previous wait loop.
The message loop reduced the same measurement to about 0.8%. XDamage sent
no patches during either idle sample.
The test drives the normal Rust preview WebSocket,
applies its parameter event through the rack REST endpoint and measures
the native Klangkern engine output on a separate dummy JACK server.

On the Pi's 4 KiB kernel, the Windows 3 Band EQ returned a 392 × 372 preview
frame. Dragging Master produced VST parameter 6 with normalized value
`0.5789473653`, from a default of `0.5`. The rack API stored that value
and the 750 Hz test signal at the JACK sink changed RMS from `0.14142135`
to `0.21909840`. This was a functional test on a dummy device. It did not
change the live HiFiBerry routing or qualify realtime performance.

Build the Windows target with MinGW, the pinned VST3 SDK, static MinGW
Protobuf 3.21.12, and C++ bindings generated from
`protocol/vst3_worker.proto` using Protobuf 3.21.12. Set
`KLANGKERN_VST3_SDK`, `KLANGKERN_WINDOWS_PROTOBUF` and
`KLANGKERN_GENERATED_PROTOBUF` at CMake configure time.
On the Pi, configure Box64 and Wine as above, and set
`KLANGKERN_WINDOWS_VST_WINE` and `KLANGKERN_WINDOWS_VST_WORKER`.
With the generated Python bindings and the repo's `scripts` directory on
`PYTHONPATH`, run the experiment with separate Wine state directories for the
editor and audio worker:

```sh
python3 scripts/experiments/test-windows-vst-preview.py \
  "$RUST_API" /path/to/3BandEQ.vst3 "$STREAM_STATE" "$EDITOR_STATE" results \
  --engine "$NATIVE_ENGINE" --drag 312 138 312 80
```

## Enable the experimental rack integration

The Windows audio and editor workers are C++ executables running in separate
Wine processes. The Rust API handles the editor WebSocket, reads the worker's
Protobuf catalog and opens the stream pipes for the realtime C++ engine.
Python is used by the experimental test tools.

On the Pi's 4 KiB kernel, set these variables in the audio and preview
API supervisor and preview launcher's environment:

| Variable | Value |
|---|---|
| `KLANGKERN_WINDOWS_VST_DIRECTORY` | Dedicated operator-installed Windows x64 VST3 bundle directory |
| `KLANGKERN_WINDOWS_VST_WORKER` | Path to the built Windows worker executable |
| `KLANGKERN_WINDOWS_VST_WINE` | Extracted x86-64 Wine directory containing `bin/wine` |
| `KLANGKERN_WINDOWS_VST_STATE_ROOT` | Private directory with prepared Wine states under `scan/*`, `stream/*`, and `editor/*` |
| `KLANGKERN_BOX64`, `KLANGKERN_BOX64_LIBS` | ARM64 Box64 executable and guest library directory |
| `KLANGKERN_WINDOWS_VST_EDITOR_DYNAREC` | Editor-only override. Default `1`. Set `0` to test interpreter mode with lower RAM and higher CPU use. |
| `KLANGKERN_WINDOWS_VST_EDITOR_BACKGROUND_DYNAREC` | Set `1` to restore the normal Box64 settings for Wine background processes in the shared editor host. |
| `KLANGKERN_WINDOWS_VST_LEGACY_STREAM` | Set `1` to start every Windows audio worker with private Xvfb and the standard Box64 options. |

Stream workers normally start headless. With Box64, the shipped
`scripts/experiments/box64-background.rc` leaves Dynarec enabled for the DSP
process and disables it for the listed Wine background processes. The shared
editor host uses the same profile and keeps Dynarec enabled for the editor by
default. The Rust supervisor retries a failed audio startup handshake once with the legacy
configuration.

The scanner tries the same Box64 profile without Xvfb and disables Wine's menu
builder. A failed, empty or timed-out scan is retried once with private Xvfb and
the standard Box64 options within the existing scan budget. Editor windows
continue to use an isolated X11 display.

On the reference Pi 5, all nine installed Windows bundles produced identical
Protobuf catalog output with both profiles. Sampled peak process-tree PSS was
383–1101 MiB with Xvfb and 141–267 MiB headless. Valhalla Supermassive dropped
from 1101 to 261 MiB. To reproduce, run the worker wrapper with
`BUNDLE --scan` on a dedicated scan prefix and alternate
`KLANGKERN_WINDOWS_VST_HEADLESS_SCAN` between `0` and `1`. Compare the raw
catalog output and sample the total PSS of the wrapper's process tree from
`/proc/*/smaps_rollup`.

Each state directory contains its own initialized `prefix`. Prepare one scan
state and enough stream states for the simultaneous Windows effects in the
rack, with up to eight instances per class. The scanner records the
catalog without launching its audio workers. The engine tells the Rust
supervisor to start a Wine stream when a Windows slot receives an instance
and to stop that stream when the instance leaves the rack. An assigned
effect passes time-aligned dry audio while Wine starts.
Shared-display preview uses one Wine editor state. When an editor opens, the
preview API sizes the hidden window cache to the number of loaded Windows VST3
instances with configured previews. Standalone previews use the configured
editor count. The host reuses original windows and evicts the least recently
closed hidden editor first. Each state is locked while in use. Windows and native Linux
have catalog limits of sixteen and eight classes, respectively. Windows scanning has a separate
time budget and the 64 rack slots are shared by all effect formats.
Windows entries appear as `(Windows)` in the VST3 picker. Pass their bundle
and class ID to the preview launcher to make their editor available.

On the reference Pi 5, an isolated shared editor host alternated ten times
between TAL Chorus and Valhalla Supermassive, sending the rack parameters
after each open. The two-entry cache reused both X11 window IDs and reduced
peak `probe.exe` PSS from 863 to 826 MiB. After both editors had opened, time
to the first WebSocket image dropped from 37–201 ms to 7–14 ms. PSS was
sampled from `/proc/<pid>/smaps_rollup`.

## Requirements for a Klangkern OS image

Treat Windows VST3 as an optional package set. The ARM64 engine, Rust API,
React interface and native Linux plug-ins can run without it.

| Layer | Requirements |
|---|---|
| Kernel | ARM64 Linux with 4096-byte pages and user, mount, PID and network namespaces for Bubblewrap. Verify `getconf PAGESIZE` on the target. For a Pi 5 image, verify the HiFiBerry DAC8x/ADC8x and JACK on that kernel too. |
| Translation | Native ARM64 Box64 and a compatible portable x86-64 Wine runtime with `bin/wine` and `bin/wineserver`. Supply the guest libraries used by that Wine build, including the tested `libgcc_s.so.1`, `libstdc++.so.6` and `libunwind.so.8`. The reference test used Box64 `v0.4.5-1` and Wine 11.16 WoW64. |
| Build | Cross-compile `engine/vst3/windows` with CMake and a 64-bit MinGW C++ toolchain. Supply the pinned VST3 SDK, static MinGW Protobuf and matching generated C++ bindings for the worker protocol using `KLANGKERN_VST3_SDK`, `KLANGKERN_WINDOWS_PROTOBUF` and `KLANGKERN_GENERATED_PROTOBUF`. Ship the resulting `klangkern-vst3-windows.exe`. Python is only used by test tooling. |
| Runtime isolation | Install Bubblewrap, Bash, `file`, `flock`, Xvfb, `xvfb-run` and `xauth`. Run under the Klangkern service account with the dedicated plug-in directory and private pre-initialized Wine prefixes described above. Keep the executable, Wine runtime and plug-in bundles read-only inside the sandbox. |
| Bundle layout | Install bundles of the form `Name.vst3/Contents/x86_64-win/Name.vst3`, with exactly one x86-64 PE32+ DLL in the architecture directory. Windows VST2 DLLs are outside the rack integration. |
| Editor preview | Add X11 tools, including `xwininfo`, and the XDamage/XFixes extensions. Run the preview API under the same service account and home directory as the audio API so both read the same switch. Route `/api/effects/editor/ws` to the preview API, preserving same-origin headers. The shared Xvfb launcher starts Wine on the first Windows editor request. |

Use the environment variables above to wire both API services to the packaged
runtime. Validate discovery, DSP, native editor interaction, and worker
shutdown via **Settings → VST3 → Windows VST3** on the target before
including the package set in an OS release.
