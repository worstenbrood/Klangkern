# Klangkern OS for Raspberry Pi 5

The appliance uses Raspberry Pi OS Lite 64-bit (Debian Trixie). The scripts in this directory build or stage components into separate output directories. Assemble the staged files into a Raspberry Pi OS Lite image before writing it to a USB drive.

## Profiles

| Profile | Contents |
| --- | --- |
| Base | Native audio engine, JACK and ALSA, Rust API, and built React frontend. |
| `--lan-web` | HTTP on port 80 for private IPv4 clients through the systemd socket proxy. |
| `--native-vst3` | Native ARM64 VST3 scanner and DSP worker with Bubblewrap isolation. |
| `--preview` | Native VST3 support plus Xvfb and the optional editor preview service. |
| `--windows-vst3` | Experimental Windows x64 VST3 support through Wine WoW64 and Box64. Includes the native scanner. Add `--preview` for browser-based editors. |

Install the [base package list](packages/base.txt) in the image with `--no-install-recommends`. Add the [native VST3](packages/native-vst3.txt), [preview](packages/preview.txt) and [Windows VST3](packages/windows-vst3.txt) lists as required. Windows scanning and editor fallback also need the preview package list. Let the package manager resolve dependencies and use `ldd` on ARM64 to check the staged executables.

## 4 KiB kernel and HATs

The USB test image used the distribution's `linux-image-rpi-v8` kernel, release `6.18.65+rpt-rpi-v8`. Keep the Raspberry Pi firmware, DTBs, initramfs and modules that ship with the image. Copy [pi5-4k.conf](boot/pi5-4k.conf) to the boot partition as `klangkern-4k.conf` and add `include klangkern-4k.conf` to the image's `config.txt` under `[all]`. This selects `kernel8.img` on the Pi 5. Verify the running release with `uname -r` and check that `getconf PAGESIZE` returns `4096`. [Raspberry Pi kernel documentation](https://www.raspberrypi.com/documentation/computers/linux_kernel.html)

For a custom kernel, [build-kernel.sh](scripts/build-kernel.sh) builds the source commit pinned in [versions.env](versions.env) and stages the kernel, DTBs and modules together. Set `CROSS_COMPILE=aarch64-linux-gnu-` on a non-ARM64 Linux build host.

```sh
. os/versions.env
git clone https://github.com/raspberrypi/linux.git pi-linux
git -C pi-linux checkout --detach "$PI_KERNEL_COMMIT"
bash os/scripts/build-kernel.sh pi-linux kernel-out
```

- **Raspiaudio 8xIN+8xOUT.** Copy [raspiaudio-8x8.conf](boot/raspiaudio-8x8.conf) to the boot partition and include it from `config.txt` when the selected kernel provides `hifiberry-dac8x.dtbo`. Check capture and playback with `arecord -l` and `aplay -l`. [Raspiaudio installation guide](https://forum.raspiaudio.com/t/8xout-8xin-out-for-raspberry-pi5-installation-guide/1273)
- **PiMIDI.** The USB test image includes the module and overlay. Enable [pimidi.conf.example](boot/pimidi.conf.example) only for a compatible HAT stack and match its selector to the board. On the reference stack, Raspiaudio uses GPIO22 for I²S and PiMIDI uses the same pin for reset. `sel=2` selects I²C address `0x22` and GPIO6 for Data Ready. The reset wiring stays on GPIO22. Leave PiMIDI disabled with this stack. [PiMIDI pin specification](https://blokas.io/pimidi/docs/specs/#gpio-pins-used) · [Selector settings](https://blokas.io/pimidi/docs/advanced-configuration/#sel-positions)

## Application and systemd

Build the engine, API and web frontend from the same commit using the [project README](../README.md#build-from-source). Put the two executable binaries, `klangkern` and `klangkern-api`, in the artifact directory. Copy the contents of `web/dist` into its `web/` directory. Add `klangkern-vst3-probe` for VST3 support and build it with `-DKLANGKERN_VST3_EDITOR=ON` for editor previews. The Windows profile also requires `klangkern-vst3-windows.exe` and the compatibility files described below.

```sh
bash os/scripts/stage.sh artifacts appliance-overlay --lan-web
bash os/scripts/stage.sh artifacts appliance-preview-overlay --preview --windows-vst3
```

Copy the selected overlay into the mounted image root filesystem with root ownership. Set `rootfs` to that mount point. Create the service user and enable the audio service.

```sh
sudo systemd-sysusers --root="$rootfs"
sudo systemctl --root="$rootfs" enable klangkern.service
```

The service runs as `klangkern`, stores state under `/var/lib/klangkern`, uses `/run/klangkern/engine.sock` and serves HTTP on `127.0.0.1:5080`. After boot, choose the audio device in **Settings** and connect the intended routes. Outputs start muted.

### LAN and editor access

For the `--lan-web` profile, enable `klangkern-lan.socket` in the image with `systemctl --root="$rootfs" enable klangkern-lan.socket`. Open `http://<pi-ip>/` after boot. The private IPv4 filter requires cgroup BPF. Every allowed client can control the rack, so use a trusted LAN without port forwarding.

Enable `klangkern-preview.service` in the image for native editor previews. The preview service listens on loopback port 5081 and uses the VST3 catalog published by the audio supervisor at startup and after a successful live rescan. The [example Caddy configuration](config/preview.Caddyfile) routes the editor WebSocket to the preview service and the rest of the app to the audio API. The LAN image serves both from the same origin.

## Experimental Windows VST3 runtime

[versions.env](versions.env) records the pinned Wine and Box64 build inputs and the separately tested versions. The 0.4.6 appliance image verified a Windows plug-in scan with the pinned Wine 11.23 and Box64 `v0.4.5-2` pair.

On an ARM64 Linux builder with Git, CMake, a C compiler, Python and XZ support, download the pinned portable Wine WoW64 archive and build Box64. [Wine WoW64 archive](https://github.com/Kron4ek/Wine-Builds/releases/tag/11.23)

```sh
. os/versions.env
git clone https://github.com/ptitSeb/box64.git box64-src
git -C box64-src checkout --detach "$BOX64_COMMIT"
curl --fail --location --remote-name \
  "https://github.com/Kron4ek/Wine-Builds/releases/download/$WINE_VERSION/$WINE_ARCHIVE"
bash os/scripts/build-compat.sh box64-src "$WINE_ARCHIVE" compat-out
```

Copy `compat-out/compat` into the artifact directory. Build the Windows worker with MinGW, the pinned VST3 SDK and static Protobuf 3.21.12, using matching generated C++ bindings. [Windows worker build instructions](../docs/hardware/WINDOWS_VST_EXPERIMENT.md#requirements-for-a-klangkern-os-image)

On the appliance, initialize a clean 64-bit Wine template and prepare the isolated prefix pool. Choose the number of stream prefixes based on how many Windows effects need to process audio concurrently.

```sh
sudo -u klangkern /opt/klangkern/scripts/init-wine-prefix.sh \
  /var/lib/klangkern/prefix-template
sudo -u klangkern /opt/klangkern/scripts/prepare-wine-prefixes.sh \
  /var/lib/klangkern/prefix-template 4
```

The helper preserves existing prefixes and creates separate scanner, editor and audio-worker prefixes. Prepare a fresh pool for a Wine upgrade. Enable **Windows VST3** in Settings after checking the 4 KiB kernel and sandbox. Record source versions and include applicable license notices when distributing an image.

### Experimental ARM64 Wine with FEX

Use the `--windows-vst3-fex` profile to test FEX on a separate Pi 5 USB drive with the 4 KiB kernel. Build native ARM64 Wine with ARM64EC support and integrate the matching FEX Wine modules following the upstream build guide. Stage the complete, relocatable runtime under `artifacts/compat/wine/` with native `bin/wine` and `bin/wineserver`. The runtime must already be configured to load FEX for x64 Windows processes. Keep the matching Unix libraries from the same FEX build if that build uses them. Include the normal x64 `klangkern-vst3-windows.exe` worker in `artifacts/`. [FEX ARM64EC build guide](https://wiki.fex-emu.com/index.php/Development:ARM64EC)

Pass `--windows-vst3-fex` as the second argument to `assemble-image.sh`, or use `stage.sh artifacts overlay --preview --windows-vst3-fex` to produce the overlay only. This profile starts ARM64 Wine directly for prefix creation, scans, DSP and editors. It uses the separate prefix pool `/var/lib/klangkern/.klangkern/wine-fex`. With the service environment loaded, initialise a fresh template with `init-wine-prefix.sh` as the Klangkern service user, then populate the pool with `prepare-wine-prefixes.sh TEMPLATE 8` before scanning. Keep a separate template for the Box64 profile.

On the Pi, verify an x64 plug-in scan, audio processing and a native editor before comparing performance. Use the same rack and JACK settings for both profiles. Record XRUNs, audio block timing, editor startup time, CPU and proportional RAM. The existing `--windows-vst3` profile selects Box64.

To switch between the two backends in **Settings → VST3**, start with the Box64 profile. Install the secondary ARM64 Wine runtime and set `KLANGKERN_WINDOWS_VST_FEX_WINE` to its root and `KLANGKERN_WINDOWS_VST_FEX_STATE_ROOT` to a separate absolute prefix-pool path in `/etc/klangkern/windows-vst3.env`. Initialise the secondary template with `init-wine-prefix.sh FEX_TEMPLATE --fex` and populate its pool with `prepare-wine-prefixes.sh FEX_TEMPLATE 8 --fex`. Restart the service stack once to load the environment. The backend selector becomes available when the secondary runtime and its scan, editor and stream prefixes are present. Changing the selection while Windows VST3 is enabled restarts audio with outputs muted.

## Build the complete LAN image

On a 4 KiB ARM64 Linux builder, put the application and compatibility artifacts described above in a new build directory under `artifacts/`. Decompress a trusted Raspberry Pi OS Lite ARM64 image into the same directory as `base.img`. The scripts modify that disposable copy in place. Run from a native Linux checkout.

```sh
build=/absolute/path/to/new-image-build
sudo unshare --mount --propagation private bash os/scripts/assemble-image.sh "$build"
sudo unshare --mount --propagation private bash os/scripts/finalize-image.sh "$build"
xz -T2 -1 -c "$build/base.img" > "$build/klangkern-pi5-4k-lan.img.xz"
xz -t "$build/klangkern-pi5-4k-lan.img.xz"
(cd "$build" && sha256sum klangkern-pi5-4k-lan.img.xz > klangkern-pi5-4k-lan.img.xz.sha256)
```

This profile uses Caddy on port 80 for private IPv4 clients and routes the editor WebSocket to the preview service. For SSH on an image built with this profile, configure an account and public key in Imager. If the Windows runtime is installed, enable **Windows VST3** in Settings as needed.

The 0.4.6 build used kernel 6.18.65+rpt-rpi-v8 and an OS Lite base archive with SHA-256 `50496ffaac63ec8c0de8b0677ba0d6239f8525d4e3033fb87746ad7daaf85322`. Filesystem checks, isolated LAN access and key-only SSH configuration passed. The staged Wine 11.23 and Box64 build scanned TAL-Chorus-LX and returned its stereo buses and parameters over the worker's Protobuf protocol. Physical USB boot, HAT audio and native preview interaction from this image remain to be tested.

## Install the USB image with Raspberry Pi Imager

1. Get the Klangkern Raspberry Pi 5 `.img.xz` and verify its SHA-256 checksum before writing.
2. Select **Raspberry Pi 5** in Imager. If a matching `.rpi-imager-manifest` is available, open it in Imager and select **Klangkern OS**. Otherwise, choose **Use custom** and select the `.img.xz` directly.
3. Under **Storage**, select a spare USB drive. Imager erases the selected drive. Under **OS Customisation**, enter your Wi-Fi network name, password and country. If **Use custom** skips customisation, open the matching manifest or connect Ethernet for the first boot.
4. Select **Write**, wait for verification, then eject the drive and plug it into the powered-off Pi. Power it on. If it boots from an existing microSD card instead, power off and temporarily remove the card.
5. Find the Pi’s IPv4 address in your router’s device list and open `http://<pi-ip>/` from the same trusted LAN. SSH is optional for browser setup. Confirm the audio device in **Settings** before routing or unmuting.

See the [Raspberry Pi Imager guide](https://www.raspberrypi.com/documentation/computers/imager.html#write-an-image) for the writing and customisation screens, and the [main README](../README.md#add-your-first-vst3-effect) for adding plug-ins from the browser.

## USB image verification

1. Verify the boot device, kernel release and 4 KiB page size. Check ALSA capture and playback ports. Run `amidi -l` for supported MIDI hardware.
2. Check `klangkern.service`, open the browser interface and verify that outputs start muted. Select the card and test one routed channel at low volume.
3. For VST3 profiles, check sandbox startup, scanning, audio processing and native editor interaction. Check that removing an effect releases its worker and that disabling Windows support stops the Windows workers and editor host.
4. Record the image and runtime versions, XRUNs and memory use with the target rack.

The USB image's filesystems, application startup and HTTP forwarding were tested offline or in isolation. Physical USB boot and end-to-end audio from that image still need verification.
