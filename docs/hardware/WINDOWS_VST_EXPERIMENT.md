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

Rack streaming, parameter synchronization and browser editor capture are
outside this probe. A rack experiment would first need an ARM64 runtime that
can run the probe, then a persistent Windows worker that exchanges frames
with the ARM64 engine using `protocol/vst3_worker.proto`. The Windows worker
would need binary stdin and stdout, with logging on stderr. A Windows editor
would need an HWND host visible through Wine on a private Xvfb display before
the current browser capture can use it. Realtime timing needs measurement on
the target Pi before any integration.
