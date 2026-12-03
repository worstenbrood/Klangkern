"""Use the native engine, with a private dummy JACK server, to measure a VST edit."""

import ctypes
import json
import math
import os
from pathlib import Path
import subprocess
import time
import urllib.request

from vst3_catalog import kind_for, quoted

SERVER = "klangkern-windows-vst-test"
RATE = 48000
FRAME_COUNT = 1024
PORT = 15085
FREQUENCY = 750


def catalog(plugin):
    kind = kind_for(plugin.class_id.upper())
    fields = [str(kind), quoted(plugin.class_id.upper()), quoted(plugin.name)]
    for bus in (plugin.inputs[0], plugin.outputs[0]):
        fields.extend((quoted(bus.name), str(bus.channels)))
    fields.append(str(len(plugin.parameters)))
    for param in plugin.parameters:
        fields.extend((quoted(str(param.id)), quoted(param.name), quoted(param.unit),
                       str(param.default_normalized), str(1 / param.steps if param.steps else 0.001),
                       str(int(param.host_bypass))))
    return kind, " ".join(fields)


def api(path, payload=None):
    body = json.dumps(payload).encode() if payload is not None else None
    request = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", data=body,
                                     headers={"Content-Type": "application/json"},
                                     method="PUT" if body is not None else "GET")
    with urllib.request.urlopen(request, timeout=4) as response:
        data = response.read()
        return json.loads(data) if data else None


def own_process(stack, log, command, **options):
    process = subprocess.Popen(command, stderr=log, **options)

    def close():
        if process.poll() is None:
            process.terminate()
            try:
                process.wait(3)
            except subprocess.TimeoutExpired:
                process.kill()
                process.wait()

    stack.callback(close)
    return process


def start(stack, engine_path, worker_command, worker_env, plugin, directory, output):
    socket_path = directory / "engine.sock"
    home = directory / "home"
    (home / ".klangkern").mkdir(parents=True)
    test_env = dict(os.environ, HOME=str(home), JACK_DEFAULT_SERVER=SERVER, JACK_NO_START_SERVER="1")
    jack_log = stack.enter_context((output / "dummy-jack.log").open("wb"))
    jack = own_process(stack, jack_log,
                       ["jackd", "-r", "-n", SERVER, "-d", "dummy", "-r", str(RATE), "-p", str(FRAME_COUNT)],
                       env=test_env, stdout=jack_log)
    for _ in range(75):
        if jack.poll() is not None:
            raise RuntimeError("Private dummy JACK server stopped")
        if subprocess.run(["jack_lsp"], env=test_env, stdout=subprocess.DEVNULL,
                          stderr=subprocess.DEVNULL).returncode == 0:
            break
        time.sleep(.1)
    else:
        raise TimeoutError("Private dummy JACK server did not start")
    worker_log = stack.enter_context((output / "rack-worker.log").open("wb"))
    worker = own_process(stack, worker_log, worker_command + [plugin.class_id, "--stream", str(RATE)],
                         env=worker_env, stdin=subprocess.PIPE, stdout=subprocess.PIPE)
    kind, entry = catalog(plugin)
    fds = (worker.stdin.fileno(), worker.stdout.fileno())
    engine_log = stack.enter_context((output / "rack-engine.log").open("wb"))
    engine = own_process(stack, engine_log, [str(engine_path.resolve()), str(socket_path)], pass_fds=fds,
                         env=dict(test_env, KLANGKERN_VST3_CATALOG=entry,
                                  KLANGKERN_VST3_WORKERS=f"{kind} {fds[0]} {fds[1]}"), stdout=engine_log)
    worker.stdin.close()
    worker.stdout.close()
    for _ in range(100):
        if engine.poll() is not None:
            raise RuntimeError("Private Klangkern engine stopped")
        if socket_path.is_socket():
            return socket_path, home, kind
        time.sleep(.05)
    raise TimeoutError("Private Klangkern engine socket did not appear")


class JackSignal:
    def __init__(self):
        os.environ["JACK_DEFAULT_SERVER"] = SERVER
        self.jack = ctypes.CDLL("libjack.so.0")
        ptr = ctypes.c_void_p
        uint = ctypes.c_uint
        string = ctypes.c_char_p
        callback_type = ctypes.CFUNCTYPE(ctypes.c_int, uint, ptr)
        signatures = {
            "jack_client_open": (ptr, [string, uint, ctypes.POINTER(uint)]),
            "jack_port_register": (ptr, [ptr, string, string, ctypes.c_ulong, ctypes.c_ulong]),
            "jack_port_get_buffer": (ctypes.POINTER(ctypes.c_float), [ptr, uint]),
            "jack_set_process_callback": (ctypes.c_int, [ptr, callback_type, ptr]),
            "jack_activate": (ctypes.c_int, [ptr]),
            "jack_connect": (ctypes.c_int, [ptr, string, string]),
            "jack_client_close": (ctypes.c_int, [ptr]),
        }
        for name, (result, arguments) in signatures.items():
            function = getattr(self.jack, name)
            function.restype = result
            function.argtypes = arguments
        status = uint()
        self.client = self.jack.jack_client_open(b"test-signal", 1, ctypes.byref(status))
        if not self.client:
            raise RuntimeError(f"Could not open private JACK server: {status.value}")
        audio_type = b"32 bit float mono audio"
        self.source = self.jack.jack_port_register(self.client, b"source", audio_type, 2, 0)
        self.sink = self.jack.jack_port_register(self.client, b"sink", audio_type, 1, 0)
        self.pattern = [0.2 * math.sin(2 * math.pi * FREQUENCY * i / RATE) for i in range(FRAME_COUNT)]
        self.level = 0.0
        self.callback = callback_type(self.process)
        assert self.jack.jack_set_process_callback(self.client, self.callback, None) == 0
        assert self.jack.jack_activate(self.client) == 0
        assert self.jack.jack_connect(self.client, b"test-signal:source", b"klangkern:in_1") == 0
        assert self.jack.jack_connect(self.client, b"klangkern:out_1", b"test-signal:sink") == 0

    def process(self, length, _):
        source = self.jack.jack_port_get_buffer(self.source, length)
        sink = self.jack.jack_port_get_buffer(self.sink, length)
        for index in range(length):
            source[index] = self.pattern[index % FRAME_COUNT]
        self.level = math.sqrt(sum(sink[index] ** 2 for index in range(length)) / length)
        return 0

    def measure(self):
        time.sleep(.5)
        return self.level

    def close(self):
        self.jack.jack_client_close(self.client)


def attach(stack, plugin, kind):
    for _ in range(80):
        status = api("/api/status")
        if kind in status.get("vst3AvailableKinds", []):
            break
        time.sleep(.15)
    else:
        raise RuntimeError("The Windows worker did not become available")
    rack = status["effectRack"]
    rack["slots"][0] = {"kind": kind, "sources": 1, "rightSources": 1, "wet": 1,
                        "bypass": False, "parameters": [p.default_normalized for p in plugin.parameters]}
    rack["routes"][0] = len(rack["routes"]) + 1
    api("/api/effects/rack", rack)
    api("/api/channels/1/mute", {"value": False})
    signal = JackSignal()
    stack.callback(signal.close)
    return signal


def apply_edit(signal, index, changed):
    before = signal.measure()
    rack = api("/api/status")["effectRack"]
    rack["slots"][0]["parameters"][index] = changed
    api("/api/effects/rack", rack)
    after = signal.measure()
    stored = api("/api/status")["effectRack"]["slots"][0]["parameters"][index]
    print(json.dumps({"rack_parameter": stored, "jack_rms_before": before, "jack_rms_after": after}),
          flush=True)
    assert math.isclose(stored, changed, abs_tol=0.000001), "Preview edit did not reach the rack"
    assert before > 0 and after > 0 and abs(after - before) > .0005, "Rack edit did not change JACK audio"
