#!/usr/bin/env python3
"""Own a named JACK server and its Klangkern engine for the saved ALSA device."""

import argparse
import fcntl
import json
import os
from pathlib import Path
import re
import signal
import socket
import subprocess
import time
from vst3_catalog import MAXIMUM_PARAMETERS as RACK_PARAMETER_CAPACITY, scan_source, start_workers


START_TIMEOUT = 5
POLL_INTERVAL = 0.25
DEFAULT_SAMPLE_RATE = 48000
DEFAULT_BUFFER_SIZE = 256
PERIOD_COUNT = 3
AUDIO_CONFIG = "audio-config.json"
SAMPLE_RATES = (44100, 48000, 88200, 96000, 176400, 192000)
BUFFER_SIZES = (64, 128, 256, 512, 1024, 2048)
BIT_DEPTHS = (0, 16, 32)
CHANNEL_CAPACITY = 8
MIXER_CHANNEL_IDS = frozenset(str(channel) for channel in range(1, CHANNEL_CAPACITY + 1))
RACK_SOURCE_CAPACITY = CHANNEL_CAPACITY * 2
RACK_DISCONNECTED = RACK_SOURCE_CAPACITY + 1
LEGACY_MAX_DRIVE = 10
LEGACY_TRIM_SCALE = 5
FULLY_WET = 1.0
MAX_FLOAT32 = 3.4028234663852886e38
SETTINGS = Path.home() / ".klangkern"


def validate_device(device):
    try:
        if not isinstance(device, dict):
            return None
        pcm = re.fullmatch(r"hw:([A-Za-z0-9_]+),(\d+)", device.get("pcm", ""))
        if not pcm or device.get("id") != f"{pcm[1]}-{pcm[2]}":
            return None
        if not all(isinstance(device.get(key), bool) for key in ("capture", "playback")):
            return None
        if not (device["capture"] or device["playback"]):
            return None
        device = dict(sampleRate=DEFAULT_SAMPLE_RATE, bufferSize=DEFAULT_BUFFER_SIZE, bitDepth=0) | device
        rate, frames, bits = device["sampleRate"], device["bufferSize"], device["bitDepth"]
        if type(rate) is not int or rate not in SAMPLE_RATES:
            return None
        if type(frames) is not int or frames not in BUFFER_SIZES:
            return None
        if type(bits) is not int or bits not in BIT_DEPTHS:
            return None
        return device
    except TypeError:
        return None


def read_json(filename):
    try:
        data = json.loads((SETTINGS / filename).read_text())
        return data if isinstance(data, dict) else None
    except (OSError, ValueError):
        return None


def effect_rack_settings(rack):
    if not isinstance(rack, dict):
        return ""
    slots, routes = rack.get("slots"), rack.get("routes")
    if (not isinstance(slots, list) or not isinstance(routes, list)
            or len(slots) != CHANNEL_CAPACITY or len(routes) != CHANNEL_CAPACITY):
        return ""
    values, wet_values = [], []
    for slot in slots:
        if not isinstance(slot, dict):
            return ""
        kind, bypass = (slot.get(key) for key in ("kind", "bypass"))
        wet = slot.get("wet")
        if wet is None:
            wet = FULLY_WET
        if type(wet) not in (int, float) or not 0 <= wet <= FULLY_WET:
            return ""
        wet_values.append(wet)
        sources = slot.get("sources")
        if "sources" not in slot:
            source = slot.get("source")
            if type(source) is not int or not 0 <= source <= RACK_SOURCE_CAPACITY:
                return ""
            sources = 1 << (source - 1) if source else 0
        parameters = slot.get("parameters")
        if "parameters" not in slot:
            parameter = slot.get("parameter")
            if type(parameter) not in (int, float) or not 0 <= parameter <= LEGACY_MAX_DRIVE or kind not in (0, 1, 2):
                return ""
            parameters = [] if kind == 0 else [parameter / LEGACY_TRIM_SCALE if kind == 2 else parameter]
        if (type(kind) is not int or kind < 0 or type(sources) is not int or not 0 <= sources < (1 << RACK_SOURCE_CAPACITY)
                or type(bypass) is not bool or not isinstance(parameters, list) or len(parameters) > RACK_PARAMETER_CAPACITY
                or any(type(value) not in (int, float) or not -MAX_FLOAT32 <= value <= MAX_FLOAT32 for value in parameters)):
            return ""
        values.extend((kind, sources, int(bypass), len(parameters), *parameters))
    if any(type(route) is not int or not 0 <= route <= RACK_DISCONNECTED for route in routes):
        return ""
    return " ".join(map(str, values + routes + wet_values))


def port_profile(device):
    configuration = read_json(AUDIO_CONFIG)
    if configuration is None:
        return {}
    profile = (configuration.get("portProfiles") or {}).get(device["id"], {})
    lines = []
    for direction in ("capture", "playback"):
        for channel, port in profile.get(direction, {}).items():
            if channel in MIXER_CHANNEL_IDS and isinstance(port, str) and not any(
                ord(character) < 32 for character in port
            ):
                lines.append(f"{direction} {channel} {json.dumps(port, ensure_ascii=False)}")
    patchbays = (configuration.get("patchbays") or {}).get(device["id"], {})
    routes = patchbays.get("mixer", {}).get("outputSources", {})
    mixer = [f"{output} {source}" for output, source in routes.items()
             if output in MIXER_CHANNEL_IDS and type(source) is int and 0 <= source <= CHANNEL_CAPACITY]
    selections = patchbays.get("effects", {}).get("outputEffects", {})
    effects = [f"{output} {effect}" for output, effect in selections.items()
               if output in MIXER_CHANNEL_IDS and type(effect) is int and effect in (0, 1)]
    drive = [f"{output} {value}" for output, value in patchbays.get("effects", {}).get("outputDrive", {}).items()
             if output in MIXER_CHANNEL_IDS and type(value) in (int, float) and 0 <= value <= LEGACY_MAX_DRIVE]
    return {"KLANGKERN_PORT_PROFILE": "\n".join(lines), "KLANGKERN_MIXER_PATCH": "\n".join(mixer),
            "KLANGKERN_EFFECTS_PATCH": "\n".join(effects), "KLANGKERN_EFFECT_DRIVE": "\n".join(drive),
            "KLANGKERN_EFFECT_RACK_PLUGINS": effect_rack_settings(patchbays.get("effectRack"))}


def write_settings(filename, contents):
    destination = SETTINGS / filename
    temporary = destination.with_suffix(".next")
    temporary.write_text(json.dumps(contents))
    temporary.replace(destination)


def write_runtime(active=None, error=None, last_good=None, scan=None, vst3_error=None):
    write_settings("audio-runtime.json", {"active": active, "error": error, "lastGood": last_good,
                   "vst3Directory": scan.folder if scan else None,
                   "vst3Revision": scan.revision if scan else None, "vst3Error": vst3_error})


def stop(process):
    if process is not None and process.poll() is None:
        process.terminate()
        try:
            process.wait(timeout=2)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def jack_ready(environment):
    try:
        return subprocess.run(["jack_lsp"], env=environment, timeout=1, check=False,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL).returncode == 0
    except subprocess.TimeoutExpired:
        return False


def engine_ready(path):
    try:
        with socket.socket(socket.AF_UNIX) as connection:
            connection.settimeout(0.25)
            connection.connect(path)
        return True
    except OSError:
        return False


def wait_ready(process, ready):
    deadline = time.monotonic() + START_TIMEOUT
    while process.poll() is None and time.monotonic() < deadline:
        if ready():
            return
        time.sleep(POLL_INTERVAL)
    raise RuntimeError("Audio process did not become ready. See the launcher logs.")


def audio_key(device):
    return tuple(device[key] for key in ("id", "sampleRate", "bufferSize", "bitDepth"))


def pcm_bit_depths(device):
    card, pcm = device["pcm"][3:].split(",")
    root = Path("/proc/asound") / card
    depths = {}
    for direction, suffix in (("capture", "c"), ("playback", "p")):
        if not device[direction]:
            continue
        for parameters in (root / f"pcm{pcm}{suffix}").glob("sub*/hw_params"):
            try:
                match = re.search(r"^format:\s*[SU](\d+)", parameters.read_text(), re.MULTILINE)
                if match:
                    depths[direction] = int(match[1])
                    break
            except OSError:
                continue
    return depths



def start(device, scan, args, environment):
    if device["capture"] and device["playback"]:
        mode = ["-d", device["pcm"]]
    else:
        mode = ["-C" if device["capture"] else "-P", device["pcm"]]
    command = ["jackd", "-r", "-n", args.server, "-d", "alsa", *mode,
               "-r", str(device["sampleRate"]), "-p", str(device["bufferSize"]), "-n", str(PERIOD_COUNT)]
    if device["bitDepth"] == 16:
        command.append("-S")
    jack = engine = None
    workers = []
    try:
        with (SETTINGS / "jack.log").open("a") as log:
            jack = subprocess.Popen(command, env=environment, stdout=log, stderr=log)
        wait_ready(jack, lambda: jack_ready(environment))
        depths = pcm_bit_depths(device)
        requested = device["bitDepth"]
        if requested and any(depths.get(direction) != requested for direction in ("capture", "playback") if device[direction]):
            raise RuntimeError(f"The selected device did not open at {requested}-bit PCM.")
        worker_env = {}
        worker_fds = ()
        vst3_error = "The launcher has no VST3 worker configured."
        if scan.worker:
            try:
                sample_rate = int(subprocess.check_output(["jack_samplerate"], env=environment, timeout=1,
                                                         stderr=subprocess.DEVNULL))
                with (SETTINGS / "vst3.log").open("a") as log:
                    worker_fds, worker_env, vst3_error = start_workers(scan, environment, log, sample_rate, workers)
            except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
                vst3_error = "The VST3 scanner could not start. See the launcher logs."
                print(f"VST3 worker unavailable: {error}", flush=True)
        with (SETTINGS / "engine.log").open("a") as log:
            engine = subprocess.Popen([args.engine, args.socket], stdout=log, stderr=log,
                                      pass_fds=worker_fds,
                                      env=dict(environment, KLANGKERN_DEVICE_PROFILE=device["id"],
                                               KLANGKERN_CAPTURE_BITS=str(depths.get("capture", 0)),
                                               KLANGKERN_PLAYBACK_BITS=str(depths.get("playback", 0)),
                                               **port_profile(device), **worker_env))
        for worker in workers:
            worker.stdin.close()
            worker.stdout.close()
        wait_ready(engine, lambda: engine_ready(args.socket))
        return jack, engine, workers, vst3_error
    except (OSError, RuntimeError):
        stop(engine)
        stop_workers(workers)
        stop(jack)
        raise


def stop_workers(workers):
    for worker in workers:
        worker.stdin.close()
        worker.stdout.close()
        stop(worker)


def run(args):
    environment = dict(os.environ, JACK_DEFAULT_SERVER=args.server, JACK_NO_START_SERVER="1")
    if jack_ready(environment) or engine_ready(args.socket):
        raise SystemExit("The JACK server or engine socket is already in use.")

    running = True

    def request_stop(*_):
        nonlocal running
        running = False

    signal.signal(signal.SIGTERM, request_stop)
    signal.signal(signal.SIGINT, request_stop)
    jack = engine = attempted = active = active_scan = vst3_error = None
    workers = []
    runtime = read_json("audio-runtime.json") or {}
    last_good = validate_device(runtime.get("lastGood")) or validate_device(read_json("audio-last-good.json"))
    write_runtime(last_good=last_good)
    try:
        while running:
            configuration = read_json(AUDIO_CONFIG)
            requested = validate_device(configuration.get("device") if configuration is not None
                                        else read_json("audio-device.json"))
            scan = scan_source(configuration, args, SETTINGS)
            if requested is not None and (requested, scan) != attempted:
                attempted = (requested, scan)
                if active and audio_key(active) == audio_key(requested) and active_scan == scan:
                    write_runtime(active["id"], last_good=last_good, scan=active_scan, vst3_error=vst3_error)
                    continue
                previous = active or last_good
                previous_scan = active_scan or scan
                stop(engine)
                stop_workers(workers)
                stop(jack)
                jack = engine = active = active_scan = vst3_error = None
                workers = []
                write_runtime(last_good=last_good)
                try:
                    jack, engine, workers, vst3_error = start(requested, scan, args, environment)
                    active = requested
                    active_scan = scan
                    last_good = active
                    write_runtime(active["id"], last_good=last_good, scan=active_scan, vst3_error=vst3_error)
                except (OSError, RuntimeError) as failure:
                    error = str(failure) if isinstance(failure, RuntimeError) else "Could not start audio. See ~/.klangkern/jack.log."
                    if previous is not None and (audio_key(previous), previous_scan) != (audio_key(requested), scan):
                        try:
                            jack, engine, workers, vst3_error = start(previous, previous_scan, args, environment)
                            active = previous
                            active_scan = previous_scan
                        except (OSError, RuntimeError):
                            pass
                    write_runtime(active["id"] if active else None, error, last_good, active_scan, vst3_error)
            if active and (jack.poll() is not None or engine.poll() is not None):
                stop(engine)
                stop_workers(workers)
                stop(jack)
                active = active_scan = jack = engine = None
                workers = []
                write_runtime(error="The audio process stopped. Select a device to start it again.", last_good=last_good)
            time.sleep(POLL_INTERVAL)
    finally:
        stop(engine)
        stop_workers(workers)
        stop(jack)
        write_runtime(last_good=last_good)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=lambda path: str(Path(path).resolve()), required=True)
    parser.add_argument("--socket", default=str(SETTINGS / "engine.sock"))
    parser.add_argument("--server", default="klangkern-live")
    parser.add_argument("--vst3-worker", type=lambda path: str(Path(path).resolve()))
    vst3_source = parser.add_mutually_exclusive_group()
    vst3_source.add_argument("--vst3-dir", type=lambda path: str(Path(path).resolve()))
    vst3_source.add_argument("--vst3-bundle", type=lambda path: str(Path(path).resolve()))
    args = parser.parse_args()
    if (args.vst3_dir or args.vst3_bundle) and not args.vst3_worker:
        parser.error("--vst3-dir and --vst3-bundle require --vst3-worker")
    SETTINGS.mkdir(mode=0o700, exist_ok=True)
    with (SETTINGS / "audio-launcher.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        run(args)


if __name__ == "__main__":
    main()
