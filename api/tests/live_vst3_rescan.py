import argparse
import json
import os
from pathlib import Path
import shutil
import socket
import subprocess
import tempfile
import time
from urllib.request import Request, urlopen
from urllib.error import HTTPError
from uuid import uuid4

parser = argparse.ArgumentParser(description="Test live catalog changes on an isolated JACK dummy server.")
for name in ("api", "engine", "signal", "worker", "scripts", "initial", "added", "log-dir"):
    parser.add_argument(f"--{name}", type=Path, required=True)
args = parser.parse_args()
stage = args.log_dir.resolve()
stage.mkdir(parents=True, exist_ok=True)
server = f"kk-rescan-{uuid4().hex[:8]}"
with socket.socket() as listener:
    listener.bind(("127.0.0.1", 0))
    port = listener.getsockname()[1]
frames = 1024
rate = 48000
initial_name = "ADelay"
added_name = "Dragonfly Hall Reverb"
origin = f"http://127.0.0.1:{port}"


def api(path="/api/status", payload=None, method=None):
    request = Request(origin + path, method=method, headers={
        "Content-Type": "application/json", "Origin": origin,
    }, data=json.dumps(payload).encode() if payload is not None else None)
    try:
        with urlopen(request, timeout=4) as response:
            body = response.read()
            return json.loads(body) if body else None
    except HTTPError as error:
        if error.code == 503 and method is None:
            raise
        raise RuntimeError(f"{path}: HTTP {error.code}: {error.read().decode()}") from error


def wait(check, timeout=40):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        try:
            result = check()
            if result:
                return result
        except OSError:
            pass
        time.sleep(.15)
    raise AssertionError("Timed out waiting for " + str(check))


def children(pid):
    lines = subprocess.check_output(["ps", "--ppid", str(pid), "-o", "pid=,comm="], text=True)
    return {name: int(pid) for pid, name in (line.split() for line in lines.splitlines())}


def plugins_in(status):
    return {plugin["name"]: plugin for plugin in status["effectPlugins"] if plugin["format"] == "vst3"}


with tempfile.TemporaryDirectory(prefix="live-rescan-", dir=stage) as temporary:
    root = Path(temporary)
    home = root / "home"
    config = home / ".klangkern"
    config.mkdir(parents=True)
    catalog = config / "vst3"
    catalog.mkdir()
    initial_bundle = args.initial.resolve()
    addition = args.added.resolve()
    shutil.copytree(initial_bundle, catalog / initial_bundle.name)
    (config / "audio-config.json").write_text(json.dumps({
        "device": {"id": "Dummy-0", "pcm": "hw:Dummy,0", "label": "Isolated JACK test",
                   "capture": True, "playback": True, "sampleRate": rate, "bufferSize": frames},
        "windowsVst3Enabled": False,
    }))
    bin_dir = root / "bin"
    bin_dir.mkdir()
    wrapper = bin_dir / "jackd"
    jackd = shutil.which("jackd")
    assert jackd, "Install JACK before running the test"
    wrapper.write_text(f'#!/bin/sh\nexec "{jackd}" -r -n {server} -d dummy -r {rate} -p {frames} -C 8 -P 8\n')
    wrapper.chmod(0o755)
    env = dict(os.environ, HOME=str(home), PATH=f"{bin_dir}:{os.environ['PATH']}",
               JACK_DEFAULT_SERVER=server, KLANGKERN_JACK_SERVER=server,
               KLANGKERN_API_PORT=str(port), KLANGKERN_AUDIO_ENGINE=str(args.engine.resolve()),
               KLANGKERN_SOCKET=str(config / "engine.sock"),
               KLANGKERN_VST3_WORKER=str(args.worker.resolve()),
               KLANGKERN_VST3_DIRECTORY=str(catalog),
               KLANGKERN_VST3_SCRIPTS=str(args.scripts.resolve()))
    env.pop("KLANGKERN_VST3_BUNDLE", None)
    env.pop("KLANGKERN_WINDOWS_VST_DIRECTORY", None)
    with (stage / "test-api.log").open("w") as log:
        process = subprocess.Popen([args.api.resolve()], env=env, stdout=log, stderr=log)
        signal = None
        try:
            wait(lambda: (api("/api/settings/audio").get("runtime") or {}).get("active") == "Dummy-0")
            start = api()
            existing = plugins_in(start)
            assert list(existing) == [initial_name], existing
            plugin = existing[initial_name]
            rack = start["effectRack"]
            rack["slots"][0] = {"kind": plugin["kind"], "sources": 1, "rightSources": 1,
                                "wet": 1, "bypass": False,
                                "parameters": [parameter["default"] for parameter in plugin["parameters"]]}
            rack["routes"][0] = 9
            api("/api/effects/rack", rack, "PUT")
            api("/api/channels/1/mute", {"value": False}, "PUT")
            signal = subprocess.Popen([args.signal.resolve()], env=env, stdout=subprocess.PIPE, text=True)
            assert signal.stdout.readline().strip() == "ready"
            wait(lambda: api()["channels"][0]["peak"] > .02)
            time.sleep(2)
            before = api()
            ids = children(process.pid)
            print("Before rescan: JACK", ids["jackd"], "engine", ids["klangkern"], "XRUNs", before["xruns"], flush=True)
            shutil.copytree(addition, catalog / addition.name)
            api("/api/settings/vst3/library/rescan", method="PUT")
            def added_status():
                status = api()
                return status if added_name in plugins_in(status) else None

            applied = wait(added_status)
            assert plugins_in(applied)[added_name]["kind"] in applied["vst3AvailableKinds"]
            # Removing an unused class should update the catalog without interrupting the rack.
            shutil.rmtree(catalog / addition.name)
            api("/api/settings/vst3/library/rescan", method="PUT")
            wait(lambda: added_name not in plugins_in(api()))
            time.sleep(2)
            after = api()
            end_ids = children(process.pid)
            assert {name: end_ids[name] for name in ("jackd", "klangkern")} == {
                name: ids[name] for name in ("jackd", "klangkern")
            }
            assert before["xruns"] == after["xruns"], (before["xruns"], after["xruns"])
            assert before["effectRack"] == after["effectRack"]
            assert not after["channels"][0]["mute"]
            signal.terminate()
            output, _ = signal.communicate(timeout=5)
            blocks, gaps = map(int, output.split())
            assert blocks >= 100 and gaps == 0, (blocks, gaps)
            print(f"After two rescans: same PIDs, {after['xruns']} XRUNs, {blocks} measured audio blocks, {gaps} silent blocks.")
        finally:
            if signal and signal.poll() is None:
                signal.terminate()
                signal.wait(timeout=5)
            log.flush()
            for name in ("vst3.log", "audio-runtime.json"):
                if (config / name).exists():
                    shutil.copy2(config / name, stage / ("test-" + name))
            process.terminate()
            process.wait(timeout=20)
