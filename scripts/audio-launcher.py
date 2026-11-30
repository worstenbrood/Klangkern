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


START_TIMEOUT = 5
POLL_INTERVAL = 0.25
DEFAULT_SAMPLE_RATE = 48000
DEFAULT_BUFFER_SIZE = 256
PERIOD_COUNT = 3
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
        if type(rate) is not int or rate not in (44100, 48000, 88200, 96000, 176400, 192000):
            return None
        if type(frames) is not int or frames not in (64, 128, 256, 512, 1024, 2048):
            return None
        if type(bits) is not int or bits not in (0, 16, 32):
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


def read_device():
    configuration = read_json("audio-config.json")
    return validate_device(configuration.get("device")) if configuration is not None else validate_device(
        read_json("audio-device.json"))


def effect_rack_settings(rack):
    if not isinstance(rack, dict):
        return ""
    slots, routes = rack.get("slots"), rack.get("routes")
    if not isinstance(slots, list) or not isinstance(routes, list) or len(slots) != 8 or len(routes) != 8:
        return ""
    values = []
    for slot in slots:
        if not isinstance(slot, dict):
            return ""
        kind, source, bypass, parameter = (slot.get(key) for key in ("kind", "source", "bypass", "parameter"))
        if (type(kind) is not int or kind not in range(3) or type(source) is not int or source not in range(17)
                or type(bypass) is not bool or type(parameter) not in (int, float) or not 0 <= parameter <= 10):
            return ""
        values.extend((kind, source, int(bypass), parameter))
    if any(type(route) is not int or route not in range(18) for route in routes):
        return ""
    return " ".join(map(str, values + routes))


def port_profile(device):
    configuration = read_json("audio-config.json")
    if configuration is None:
        return {}
    profile = (configuration.get("portProfiles") or {}).get(device["id"], {})
    lines = []
    for direction in ("capture", "playback"):
        for channel, port in profile.get(direction, {}).items():
            if channel in ("1", "2", "3", "4", "5", "6", "7", "8") and isinstance(port, str) and not any(
                ord(character) < 32 for character in port
            ):
                lines.append(f"{direction} {channel} {json.dumps(port, ensure_ascii=False)}")
    patchbays = (configuration.get("patchbays") or {}).get(device["id"], {})
    routes = patchbays.get("mixer", {}).get("outputSources", {})
    mixer = [f"{output} {source}" for output, source in routes.items()
             if output in ("1", "2", "3", "4", "5", "6", "7", "8") and type(source) is int and 0 <= source <= 8]
    selections = patchbays.get("effects", {}).get("outputEffects", {})
    effects = [f"{output} {effect}" for output, effect in selections.items()
               if output in ("1", "2", "3", "4", "5", "6", "7", "8") and type(effect) is int and effect in (0, 1)]
    drive = [f"{output} {value}" for output, value in patchbays.get("effects", {}).get("outputDrive", {}).items()
             if output in ("1", "2", "3", "4", "5", "6", "7", "8") and type(value) in (int, float) and 0 <= value <= 10]
    return {"KLANGKERN_PORT_PROFILE": "\n".join(lines), "KLANGKERN_MIXER_PATCH": "\n".join(mixer),
            "KLANGKERN_EFFECTS_PATCH": "\n".join(effects), "KLANGKERN_EFFECT_DRIVE": "\n".join(drive),
            "KLANGKERN_EFFECT_RACK": effect_rack_settings(patchbays.get("effectRack"))}


def write_settings(filename, contents):
    destination = SETTINGS / filename
    temporary = destination.with_suffix(".next")
    temporary.write_text(json.dumps(contents))
    temporary.replace(destination)


def write_runtime(active=None, error=None, last_good=None):
    write_settings("audio-runtime.json", {"active": active, "error": error, "lastGood": last_good})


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



def start(device, args, environment):
    if device["capture"] and device["playback"]:
        mode = ["-d", device["pcm"]]
    else:
        mode = ["-C" if device["capture"] else "-P", device["pcm"]]
    command = ["jackd", "-r", "-n", args.server, "-d", "alsa", *mode,
               "-r", str(device["sampleRate"]), "-p", str(device["bufferSize"]), "-n", str(PERIOD_COUNT)]
    if device["bitDepth"] == 16:
        command.append("-S")
    jack = engine = None
    try:
        with (SETTINGS / "jack.log").open("a") as log:
            jack = subprocess.Popen(command, env=environment, stdout=log, stderr=log)
        wait_ready(jack, lambda: jack_ready(environment))
        depths = pcm_bit_depths(device)
        requested = device["bitDepth"]
        if requested and any(depths.get(direction) != requested for direction in ("capture", "playback") if device[direction]):
            raise RuntimeError(f"The selected device did not open at {requested}-bit PCM.")
        with (SETTINGS / "engine.log").open("a") as log:
            engine = subprocess.Popen([args.engine, args.socket], stdout=log, stderr=log,
                                      env=dict(environment, KLANGKERN_DEVICE_PROFILE=device["id"],
                                               KLANGKERN_CAPTURE_BITS=str(depths.get("capture", 0)),
                                               KLANGKERN_PLAYBACK_BITS=str(depths.get("playback", 0)), **port_profile(device)))
        wait_ready(engine, lambda: engine_ready(args.socket))
        return jack, engine
    except (OSError, RuntimeError):
        stop(engine)
        stop(jack)
        raise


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
    jack = engine = attempted = active = None
    runtime = read_json("audio-runtime.json") or {}
    last_good = validate_device(runtime.get("lastGood")) or validate_device(read_json("audio-last-good.json"))
    write_runtime(last_good=last_good)
    try:
        while running:
            requested = read_device()
            if requested is not None and requested != attempted:
                attempted = requested
                if active and audio_key(active) == audio_key(requested):
                    write_runtime(active["id"], last_good=last_good)
                    continue
                previous = active or last_good
                stop(engine)
                stop(jack)
                jack = engine = active = None
                write_runtime(last_good=last_good)
                try:
                    jack, engine = start(requested, args, environment)
                    active = requested
                    last_good = active
                    write_runtime(active["id"], last_good=last_good)
                except (OSError, RuntimeError) as failure:
                    error = str(failure) if isinstance(failure, RuntimeError) else "Could not start audio. See ~/.klangkern/jack.log."
                    if previous is not None and audio_key(previous) != audio_key(requested):
                        try:
                            jack, engine = start(previous, args, environment)
                            active = previous
                        except (OSError, RuntimeError):
                            pass
                    write_runtime(active["id"] if active else None, error, last_good)
            if active and (jack.poll() is not None or engine.poll() is not None):
                stop(engine)
                stop(jack)
                active = jack = engine = None
                write_runtime(error="The audio process stopped. Select a device to start it again.", last_good=last_good)
            time.sleep(POLL_INTERVAL)
    finally:
        stop(engine)
        stop(jack)
        write_runtime(last_good=last_good)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", type=lambda path: str(Path(path).resolve()), required=True)
    parser.add_argument("--socket", default=str(SETTINGS / "engine.sock"))
    parser.add_argument("--server", default="klangkern-live")
    args = parser.parse_args()
    SETTINGS.mkdir(mode=0o700, exist_ok=True)
    with (SETTINGS / "audio-launcher.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        run(args)


if __name__ == "__main__":
    main()
