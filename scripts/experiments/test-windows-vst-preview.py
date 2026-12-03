#!/usr/bin/env python3
"""Exercise the real preview WebSocket and worker stream on an isolated Pi."""

import argparse
import base64
from contextlib import ExitStack
import hashlib
import json
import math
import os
from pathlib import Path
import re
import select
import socket
import struct
import subprocess
import tempfile
import time
import zlib

import vst3_worker_pb2 as schema

PROTOCOL = "klangkern-editor-v2"
EDITOR_PORT = 15085
WINDOW_TITLE = "Klangkern Windows VST3 editor"
READY = 0x4B4B5635
READY_WITH_LATENCY = 0x4B4B5637
FRAME_COUNT = 128
SAMPLE_RATE = 48000
START_TIMEOUT = 90


def exact(source, size):
    data = source.read(size)
    if len(data) != size:
        raise EOFError(f"Expected {size} bytes, got {len(data)}")
    return data


class Preview:
    def __init__(self):
        self.socket = socket.create_connection(("127.0.0.1", EDITOR_PORT), timeout=5)
        nonce = base64.b64encode(os.urandom(16)).decode()
        request = (
            "GET /api/effects/editor/ws HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{EDITOR_PORT}\r\nOrigin: http://127.0.0.1:{EDITOR_PORT}\r\n"
            "Connection: Upgrade\r\nUpgrade: websocket\r\n"
            f"Sec-WebSocket-Key: {nonce}\r\nSec-WebSocket-Version: 13\r\n"
            f"Sec-WebSocket-Protocol: {PROTOCOL}\r\n\r\n"
        )
        self.socket.sendall(request.encode())
        self.reader = self.socket.makefile("rb")
        status = self.reader.readline()
        if b" 101 " not in status:
            raise RuntimeError(status)
        expected = base64.b64encode(hashlib.sha1(
            (nonce + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()
        ).digest())
        headers = {}
        while line := self.reader.readline().strip():
            name, value = line.split(b":", 1)
            headers[name.lower()] = value.strip()
        assert headers[b"sec-websocket-accept"] == expected

    def receive(self):
        opcode, size = exact(self.reader, 2)
        if size == 126:
            size, = struct.unpack("!H", exact(self.reader, 2))
        elif size == 127:
            size, = struct.unpack("!Q", exact(self.reader, 8))
        return opcode & 15, exact(self.reader, size)

    def send(self, **command):
        data = json.dumps({"editor": 1, **command}, separators=(",", ":")).encode()
        mask = os.urandom(4)
        size = bytes([0x80 | len(data)]) if len(data) < 126 else b"\xfe" + struct.pack("!H", len(data))
        self.socket.sendall(b"\x81" + size + mask + bytes(value ^ mask[i % 4] for i, value in enumerate(data)))

    def close(self):
        self.reader.close()
        self.socket.close()


def save_png(path, width, height, rgba):
    def chunk(name, data):
        return struct.pack("!I", len(data)) + name + data + struct.pack("!I", zlib.crc32(name + data))

    stride = width * 4
    raw = b"".join(b"\0" + rgba[i:i + stride] for i in range(0, len(rgba), stride))
    header = struct.pack("!2I5B", width, height, 8, 6, 0, 0, 0)
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", header)
                     + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def wait_window(environment):
    deadline = time.monotonic() + START_TIMEOUT
    while time.monotonic() < deadline:
        listing = subprocess.run(
            ["xwininfo", "-root", "-tree"], env=environment, capture_output=True, text=True, timeout=2
        ).stdout
        match = re.search(rf'(0x[0-9a-f]+) "{WINDOW_TITLE}"', listing)
        if match:
            info = subprocess.run(["xwininfo", "-id", match.group(1)], env=environment,
                                  capture_output=True, text=True, timeout=2).stdout
            if "Map State: IsViewable" in info:
                return int(match.group(1), 16)
        time.sleep(.15)
    raise TimeoutError("Wine did not create its X11 window")


def stop(process):
    if process.poll() is None:
        process.terminate()
        try:
            process.wait(3)
        except subprocess.TimeoutExpired:
            process.kill()
            process.wait()


def read_worker(worker, size):
    if not select.select([worker.stdout], [], [], START_TIMEOUT)[0]:
        raise TimeoutError("The Windows worker did not answer")
    return exact(worker.stdout, size)


def test_audio(worker, defaults, index, changed):
    ready, = struct.unpack("<I", read_worker(worker, 4))
    assert ready in (READY, READY_WITH_LATENCY)
    sine = [0.2 * math.sin(2 * math.pi * 750 * i / SAMPLE_RATE) for i in range(FRAME_COUNT)]
    audio = struct.pack(f"<{FRAME_COUNT * 2}f", *sine, *sine)

    def render(parameters):
        frame = struct.pack("<I32f", FRAME_COUNT, *parameters) + audio
        for _ in range(24):
            worker.stdin.write(frame)
            worker.stdin.flush()
            if ready == READY_WITH_LATENCY:
                read_worker(worker, 4)
            output = struct.unpack(f"<{FRAME_COUNT * 2}f", read_worker(worker, len(audio)))
        return math.sqrt(sum(x * x for x in output) / len(output))

    before = render(defaults)
    edited = defaults.copy()
    edited[index] = changed
    after = render(edited)
    print(json.dumps({"rms_before": before, "rms_after": after}), flush=True)
    assert before > 0 and after > 0 and abs(after - before) > .0005, "Editor parameter did not change DSP output"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("api", type=Path)
    parser.add_argument("bundle", type=Path)
    parser.add_argument("stream_state", type=Path)
    parser.add_argument("editor_state", type=Path)
    parser.add_argument("output", type=Path)
    parser.add_argument("--drag", nargs=4, type=int, metavar=("X", "Y", "X2", "Y2"))
    parser.add_argument("--engine", type=Path, help="Apply the preview edit through a private Klangkern rack")
    parser.add_argument("--sync", nargs=2, metavar=("PARAMETER", "VALUE"),
                        help="Verify that a host parameter update repaints the Windows editor")
    args = parser.parse_args()
    args.output.mkdir(exist_ok=True)
    wrapper = Path(__file__).with_name("run-windows-vst-worker.sh").resolve()
    command = ["bash", str(wrapper), str(args.bundle.resolve())]
    stream_env = dict(os.environ, KLANGKERN_WINDOWS_VST_STATE=str(args.stream_state.resolve()))
    with (args.output / "scan.log").open("wb") as log:
        raw = subprocess.check_output(command + ["--scan"], env=stream_env, stderr=log, timeout=START_TIMEOUT)
    size, = struct.unpack_from("!I", raw)
    plugin = schema.Reply.FromString(raw[4:4 + size]).plugin
    parameters = [item for item in plugin.parameters]
    print(json.dumps({"plugin": plugin.name, "class_id": plugin.class_id,
                      "parameters": [(p.id, p.name, p.default_normalized) for p in parameters]}), flush=True)

    with tempfile.TemporaryDirectory(prefix="kk-windows-preview-") as work, ExitStack() as stack:
        display = ":112"
        auth = Path(work) / "Xauthority"
        auth.touch(mode=0o600)
        subprocess.run(["xauth", "-f", str(auth), "add", display, "MIT-MAGIC-COOKIE-1",
                        os.urandom(16).hex()], check=True)
        environment = dict(os.environ, DISPLAY=display, XAUTHORITY=str(auth), KLANGKERN_EDITOR_DISPLAY=display)
        xvfb = subprocess.Popen(["Xvfb", display, "-screen", "0", "1280x900x24", "-nolisten", "tcp",
                                 "-auth", str(auth)])
        try:
            deadline = time.monotonic() + 5
            while subprocess.run(["xdpyinfo"], env=environment, stdout=subprocess.DEVNULL,
                                 stderr=subprocess.DEVNULL).returncode:
                if xvfb.poll() is not None or time.monotonic() > deadline:
                    raise TimeoutError("Private Xvfb did not start")
                time.sleep(.05)
            base = Path(work) / "interaction"
            for name in (str(base) + ".in", str(base) + ".out"):
                os.mkfifo(name, mode=0o600)
            editor_env = dict(environment, KLANGKERN_WINDOWS_VST_STATE=str(args.editor_state.resolve()))
            with (args.output / "editor.log").open("wb") as log, \
                    open(os.open(str(base) + ".in", os.O_RDWR), "rb") as commands, \
                    open(os.open(str(base) + ".out", os.O_RDWR), "wb") as events:
                editor = subprocess.Popen(command + [plugin.class_id, "--editor"], env=editor_env,
                                          stdin=commands, stdout=events, stderr=log)
                try:
                    window = wait_window(environment)
                    time.sleep(2)
                    tree = subprocess.check_output(["xwininfo", "-root", "-tree"], env=environment, text=True)
                    (args.output / "window-tree.log").write_text(tree)
                    socket_path, home = Path(work) / "unused-engine.sock", Path(work)
                    if args.engine:
                        import windows_vst_rack_test as rack
                        socket_path, home, kind = rack.start(stack, args.engine, command, stream_env,
                                                             plugin, Path(work), args.output)
                    api_env = dict(environment, KLANGKERN_API_PORT=str(EDITOR_PORT), HOME=str(home),
                                   KLANGKERN_SOCKET=str(socket_path),
                                   KLANGKERN_EDITOR_WINDOWS=f"{display}\t{window}\t{plugin.class_id}\t{plugin.name}\t{base}")
                    with (args.output / "api.log").open("wb") as api_log:
                        api = subprocess.Popen([str(args.api.resolve())], env=api_env, stdout=api_log, stderr=api_log)
                        try:
                            deadline = time.monotonic() + 3
                            while True:
                                try:
                                    preview = Preview()
                                    break
                                except ConnectionRefusedError:
                                    if time.monotonic() > deadline:
                                        raise
                                    time.sleep(.05)
                            try:
                                assert json.loads(preview.receive()[1])["editors"][0]["classId"] == plugin.class_id
                                preview.send(type="subscribe", active=True)
                                opcode, frame = preview.receive()
                                assert opcode == 2, frame
                                _, width, height, x, y, w, h = struct.unpack_from("<7H", frame)
                                assert (x, y, w, h) == (0, 0, width, height)
                                assert len(frame) == 14 + width * height * 4
                                save_png(args.output / "windows-vst-preview.png", width, height, frame[14:])
                                print(json.dumps({"editor_frame": [width, height]}), flush=True)
                                if args.sync:
                                    sync_editor(preview, frame, int(args.sync[0]), float(args.sync[1]))
                                if args.drag:
                                    signal = rack.attach(stack, plugin, kind) if args.engine else None
                                    index, changed = run_drag(preview, args.drag, parameters)
                                    if signal:
                                        rack.apply_edit(signal, index, changed)
                                    else:
                                        run_worker(parameters, index, changed, command, stream_env, plugin, args.output)
                            finally:
                                preview.close()
                        finally:
                            stop(api)
                finally:
                    stop(editor)
        finally:
            stop(xvfb)


def run_drag(preview, drag, parameters):
    x, y, x2, y2 = drag
    preview.send(type="pointer", x=x, y=y, button=1, pressed=True)
    for step in range(1, 9):
        preview.send(type="pointer", x=x + (x2 - x) * step // 8, y=y + (y2 - y) * step // 8,
                     button=0, pressed=False)
        time.sleep(.025)
    preview.send(type="pointer", x=x2, y=y2, button=1, pressed=False)
    expected = {item.id: item.default_normalized for item in parameters}
    while True:
        opcode, data = preview.receive()
        if opcode != 1:
            continue
        change = json.loads(data)
        if "parameter" in change and abs(change["value"] - expected.get(change["parameter"], 0)) > .05:
            break
    index = next(i for i, param in enumerate(parameters) if param.id == change["parameter"])
    changed = change["value"]
    assert 0 <= changed <= 1
    print(json.dumps({"parameter": parameters[index].name, "event": change}), flush=True)
    return index, changed


def sync_editor(preview, original, parameter, value):
    preview.send(type="parameters", values=[[parameter, value]])
    _, width, height, _, _, _, _ = struct.unpack_from("<7H", original)
    while True:
        opcode, update = preview.receive()
        if opcode == 1:
            assert "parameter" not in json.loads(update), "Host sync echoed an editor edit"
            continue
        _, updated_width, updated_height, x, y, w, h = struct.unpack_from("<7H", update)
        assert (updated_width, updated_height) == (width, height)
        for row in range(h):
            old_start = 14 + ((y + row) * width + x) * 4
            new_start = 14 + row * w * 4
            if original[old_start:old_start + w * 4] != update[new_start:new_start + w * 4]:
                print(json.dumps({"synced_parameter": parameter, "value": value,
                                  "changed_rectangle": [x, y, w, h]}), flush=True)
                return


def run_worker(parameters, index, changed, command, stream_env, plugin, output):
    defaults = [p.default_normalized for p in parameters]
    defaults += [0.0] * (32 - len(defaults))
    with (output / "worker.log").open("wb") as log:
        worker = subprocess.Popen(command + [plugin.class_id, "--stream", str(SAMPLE_RATE)],
                                  env=stream_env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=log)
        try:
            test_audio(worker, defaults, index, changed)
        finally:
            stop(worker)


if __name__ == "__main__":
    main()
