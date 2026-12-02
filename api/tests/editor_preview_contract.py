import http.client
import json
import os
from pathlib import Path
import select
import struct
import subprocess
import sys
import tempfile
import time

from Xlib import X, display
from websocket import WebSocketBadStatusException, WebSocketTimeoutException, create_connection


def expect_quiet(socket):
    socket.settimeout(0.35)
    try:
        socket.recv()
    except WebSocketTimeoutException:
        return
    raise AssertionError("Unexpected update for unchanged pixels")


def main():
    connection = display.Display()
    screen = connection.screen()
    window = screen.root.create_window(0, 0, 128, 96, 0, screen.root_depth, X.InputOutput,
                                       X.CopyFromParent, background_pixel=0,
                                       event_mask=X.ButtonPressMask | X.ButtonReleaseMask)
    window.map()
    second = screen.root.create_window(180, 0, 100, 50, 0, screen.root_depth, X.InputOutput,
                                       X.CopyFromParent, background_pixel=0)
    second.map()
    red = window.create_gc(foreground=0xff0000)
    connection.sync()
    with tempfile.TemporaryDirectory() as test_home:
        authority = os.environ.get("XAUTHORITY", str(Path.home() / ".Xauthority"))
        target = os.environ["DISPLAY"]
        first_class = "0123456789abcdef" * 2
        second_class = "fedcba9876543210" * 2
        base = str(Path(test_home) / "editor")
        for suffix in (".in", ".out"):
            os.mkfifo(base + suffix, 0o600)
        input_pipe = os.open(base + ".in", os.O_RDWR | os.O_NONBLOCK)
        output_pipe = os.open(base + ".out", os.O_RDWR | os.O_NONBLOCK)
        windows = (f"{target}\t{window.id}\t{first_class}\tFirst effect\t{base}\n"
                   f"{target}\t{second.id}\t{second_class}\tSecond effect")
        env = dict(os.environ, HOME=test_home, XAUTHORITY=authority,
                   KLANGKERN_API_PORT="15081", KLANGKERN_EDITOR_WINDOWS=windows)
        with subprocess.Popen([sys.argv[1]], env=env) as api:
            try:
                for _ in range(50):
                    client = http.client.HTTPConnection("127.0.0.1", 15081, timeout=1)
                    try:
                        client.request("GET", "/api/status")
                        response = client.getresponse()
                        assert response.status == 503
                        json.loads(response.read())
                        break
                    except ConnectionRefusedError:
                        time.sleep(.1)
                    finally:
                        client.close()
                else:
                    raise RuntimeError("API did not start")

                address = "ws://127.0.0.1:15081/api/effects/editor/ws"
                protocols = ["klangkern-editor-v2"]
                try:
                    create_connection(address + "?fps=61", subprotocols=protocols, timeout=2)
                except WebSocketBadStatusException as failure:
                    assert failure.status_code == 400
                else:
                    raise AssertionError("Out-of-range preview frame rate was accepted")
                for options in ({}, {"subprotocols": protocols, "origin": "http://example.invalid"}):
                    try:
                        create_connection(address, timeout=2, **options)
                    except WebSocketBadStatusException as failure:
                        assert failure.status_code == 403
                    else:
                        raise AssertionError("Unauthorized editor connection was accepted")
                viewport = create_connection(address + "?fps=15", subprotocols=protocols, timeout=2)
                try:
                    assert json.loads(viewport.recv())["editors"] == [
                        {"id": 1, "title": "First effect", "classId": first_class.upper()},
                        {"id": 2, "title": "Second effect", "classId": second_class.upper()},
                    ]
                    expect_quiet(viewport)
                    viewport.settimeout(2)
                    viewport.send(json.dumps({"editor": 1, "type": "subscribe", "active": True}))
                    first_frame = viewport.recv()
                    second.fill_rectangle(red, 2, 2, 4, 4)
                    connection.sync()
                    expect_quiet(viewport)
                    viewport.settimeout(2)
                    viewport.send(json.dumps({"editor": 2, "type": "subscribe", "active": True}))
                    initial = [first_frame, viewport.recv()]
                    assert sorted(struct.unpack_from("<7H", frame) for frame in initial) == [
                        (1, 128, 96, 0, 0, 128, 96), (2, 100, 50, 0, 0, 100, 50),
                    ]
                    assert sorted(map(len, initial)) == [14 + 100 * 50 * 4, 14 + 128 * 96 * 4]
                    viewport.send(json.dumps({"editor": 1, "type": "parameters", "values": [[7, .5]]}))
                    assert select.select([input_pipe], [], [], 2)[0]
                    assert os.read(input_pipe, 64) == b"7 0.5\n"
                    os.write(output_pipe, b"7 0.75\n")
                    assert json.loads(viewport.recv()) == {"editor": 1, "parameter": 7, "value": .75}
                    for pressed in (True, False):
                        viewport.send(json.dumps({"editor": 1, "type": "pointer", "x": 20, "y": 17,
                                                  "button": 1, "pressed": pressed}))
                    for _ in range(2):
                        if not connection.pending_events():
                            assert select.select([connection.fileno()], [], [], 2)[0]
                        event = connection.next_event()
                        assert (event.event_x, event.event_y, event.detail) == (20, 17, 1)
                    expect_quiet(viewport)
                    second.fill_rectangle(red, 20, 17, 5, 3)
                    connection.sync()
                    viewport.settimeout(2)
                    patch = viewport.recv()
                    assert struct.unpack_from("<7H", patch) == (2, 100, 50, 20, 17, 5, 3)
                    assert patch[14:] == b"\xff\0\0\xff" * 15
                    second.fill_rectangle(red, 20, 17, 5, 3)
                    connection.sync()
                    expect_quiet(viewport)
                    second.destroy()
                    connection.sync()
                    viewport.settimeout(2)
                    assert json.loads(viewport.recv()) == {"closed": 2}
                    window.configure(width=140, height=100)
                    connection.sync()
                    viewport.settimeout(2)
                    resized = viewport.recv()
                    assert struct.unpack_from("<7H", resized) == (1, 140, 100, 0, 0, 140, 100)
                    viewport.send(json.dumps({"editor": 1, "type": "subscribe", "active": False}))
                    time.sleep(.1)
                    window.fill_rectangle(red, 10, 10, 8, 8)
                    connection.sync()
                    expect_quiet(viewport)
                    viewport.settimeout(2)
                    viewport.send(json.dumps({"editor": 1, "type": "subscribe", "active": True}))
                    reopened = viewport.recv()
                    assert struct.unpack_from("<7H", reopened) == (1, 140, 100, 0, 0, 140, 100)
                finally:
                    viewport.close()
            finally:
                api.terminate()
                os.close(input_pipe)
                os.close(output_pipe)
    print("XDamage WebSocket contract passed")


if __name__ == "__main__":
    main()
