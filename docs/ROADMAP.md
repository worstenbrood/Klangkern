# Klangkern roadmap

## Current baseline

| Area | Status |
| --- | --- |
| Audio engine | Native JACK mixer with up to 8×8 channels, gain, EQ, faders, metering and virtual patch changes with a short fade. |
| Effects | Built-in effects, a configurable rack of up to 64 loaded slots, visible mono and stereo patching, bypass, Dry/Wet and latency compensation. The slot limit is a configuration limit. Sustainable DSP capacity depends on the plug-ins, routes and buffer size. |
| Plug-ins | Linux ARM64 VST3 scanning and hosting. Experimental Windows x64 VST3 audio and editors through Wine and Box64. The browser can manage installed bundles and display supported native editors. |
| Browser control | Mono and stereo mixer and patchbays, rack editing on desktop and touch, section-based presets, audio and VST3 settings, CPU and RAM meters, and per-worker status and memory usage. |
| Appliance | Raspberry Pi OS Lite staging with a 4 KiB kernel, systemd services and optional trusted-LAN access. A USB image was assembled and checked offline, including API startup and HTTP forwarding in isolation. Physical USB boot and end-to-end audio from that image remain open. |
| MIDI and enclosure | MIDI routing and instrument hosting remain planned. PiMIDI reset and Raspiaudio I²S share GPIO22 on the reference stack. The enclosure is still at the measurement and concept stage. |

See the [architecture](ARCHITECTURE.md), [web interface and build guide](../README.md) and [OS guide](../os/README.md) for current behavior and setup.

## Next milestones

1. **Validate the USB appliance on hardware.** Boot the Pi 5 from separate USB media. Confirm the boot device, 4 KiB pages, service startup, LAN access, 8×8 ALSA channel order and muted startup. Test audio at low volume and record end-to-end latency and XRUNs at the selected rates and buffer sizes.
2. **Measure rack capacity and recovery.** Run sustained native and Windows VST3 chains with representative plug-ins. Measure DSP load, RAM, XRUNs and editor startup and switching costs. Exercise worker failure, missing bundles, rescans and preset restoration. Verify the pinned Wine and Box64 pair packaged by the [OS build](../os/README.md#experimental-windows-vst3-runtime).
3. **Harden appliance deployment.** Make image assembly reproducible from a recorded base image and pinned artifacts. Test restart, power-loss recovery and rollback. Add authenticated LAN control and plug-in management before deployment beyond a trusted LAN.
4. **Bring up MIDI.** Choose and validate a MIDI interface that can coexist with the audio hardware. Verify port enumeration and loopback before implementing ALSA sequencer routing, MIDI learn, channel filtering, clock and transport, loop protection and panic.
5. **Extend plug-in capabilities.** Validate the requirements for instrument hosting, including MIDI event delivery and instrument state. Evaluate LV2 or CLAP separately against ARM64 availability, licensing and process isolation before adding a host backend.
6. **Validate the enclosure.** Resolve the conflicting jack measurements and verify connector and cooling clearances on the assembled stack. Print port-fit coupons before committing to a full enclosure. [Mechanical measurements](hardware/MEASUREMENTS.md)

Record the build or image version, hardware configuration and commands with each validation result. Distinguish hardware-independent tests and ARM64 builds from physical Pi results.
