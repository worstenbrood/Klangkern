#!/usr/bin/env python3
"""Exercise the API's offline HTTP and WebSocket contracts without audio hardware."""

import argparse
import base64
import http.client
import json
import os
import re
import select
import socket
import struct
from contextlib import contextmanager
from urllib.parse import urlsplit


def request(base, method, path, status, body=None, raw=None):
    connection = http.client.HTTPConnection(base.hostname, base.port, timeout=5)
    headers = {"Content-Type": "application/json"} if body is not None or raw is not None else {}
    try:
        connection.request(method, path, json.dumps(body) if body is not None else raw, headers)
        response = connection.getresponse()
        data = response.read()
        assert response.status == status, (method, path, response.status, data)
        if response.getheader("Content-Type", "").split(";", 1)[0].endswith(("/json", "+json")):
            return json.loads(data)
        return data
    finally:
        connection.close()


@contextmanager
def websocket_connection(base, path, expected, origin=None):
    with socket.create_connection((base.hostname, base.port), timeout=5) as connection:
        headers = [
            f"GET {path} HTTP/1.1", f"Host: {base.netloc}", "Connection: Upgrade",
            "Upgrade: websocket", "Sec-WebSocket-Version: 13",
            "Sec-WebSocket-Key: " + base64.b64encode(os.urandom(16)).decode(),
        ]
        if origin:
            headers.append("Origin: " + origin)
        connection.sendall(("\r\n".join(headers) + "\r\n\r\n").encode())
        with connection.makefile("rb") as stream:
            status = int(stream.readline().split()[1])
            assert status == expected, (path, status)
            if status != 101:
                yield None, None
                return
            while (line := stream.readline()) != b"\r\n":
                assert line, "WebSocket headers were truncated"
            yield connection, stream


def websocket_message(stream):
    opcode, size = stream.read(2)
    assert opcode == 0x81 and size < 128, (opcode, size)
    if size == 126:
        size = struct.unpack(">H", stream.read(2))[0]
    elif size == 127:
        size = struct.unpack(">Q", stream.read(8))[0]
    return json.loads(stream.read(size))


def websocket(base, path, expected, origin=None):
    with websocket_connection(base, path, expected, origin) as (_, stream):
        return websocket_message(stream) if stream else None


def send_subscription(connection, enabled):
    data = json.dumps({"workerStatus": enabled}).encode()
    mask = os.urandom(4)
    connection.sendall(bytes((0x81, 0x80 | len(data))) + mask
                       + bytes(value ^ mask[index % 4] for index, value in enumerate(data)))


def check_worker_subscription(base):
    path = "/api/status/ws?configuration=1&delta=1"
    with websocket_connection(base, path, 101) as (subscribed, stream), \
            websocket_connection(base, path, 101) as (observer, observer_stream):
        assert "workerStatus" not in websocket_message(stream)
        assert "workerStatus" not in websocket_message(observer_stream)
        send_subscription(subscribed, True)
        payload = websocket_message(stream)
        assert "workerStatus" in payload, payload
        if payload["workerStatus"] is not None:
            assert any(group["kind"] == "services" for group in payload["workerStatus"]), payload
        send_subscription(subscribed, False)
        assert not select.select([subscribed, observer], [], [], 3.5)[0]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("url", help="Loopback HTTP URL of an API connected to a nonexistent engine socket")
    parser.add_argument("--web", action="store_true", help="Also verify a built React frontend")
    options = parser.parse_args()
    base = urlsplit(options.url)
    status = request(base, "GET", "/api/status", 503)
    assert status["detail"] == "Audio engine unavailable"
    settings = request(base, "GET", "/api/settings/audio", 200)
    assert settings["options"] == {
        "sampleRates": [44100, 48000, 88200, 96000, 176400, 192000],
        "bufferSizes": [64, 128, 256, 512, 1024, 2048], "bitDepths": [0, 16, 32],
    }
    request(base, "GET", "/api/presets", 200)
    request(base, "POST", "/api/presets", 400, {"name": "no sections"})
    request(base, "POST", "/api/presets", 503, {"name": "offline", "mixer": True})
    request(base, "POST", "/api/presets", 503, {"NAME": "offline", "MIXER": True})
    request(base, "POST", "/api/presets/00000000-0000-0000-0000-000000000000/load", 404, {"mixer": True})
    request(base, "DELETE", "/api/presets/not-a-guid", 404)
    request(base, "PUT", "/api/settings/audio", 400, {"id": "nonexistent-device"})
    request(base, "PUT", "/api/settings/vst3", 400, {"directory": "relative/path"})
    request(base, "PUT", "/api/effects/rack", 400, {"slots": [], "routes": []})
    capacity = settings["effectRackCapacity"]
    rack = {"slots": [{"parameters": []} for _ in range(capacity)], "routes": [0] * 8}
    request(base, "PUT", "/api/effects/rack", 503, rack)
    request(base, "PUT", "/api/effects/rack", 503, {"SLOTS": [{"Parameters": ["0.25"]}] * capacity, "ROUTES": ["0"] * 8})
    for control, value in {
        "gain": 1.0, "volume": 1.4125375446, "mute": True, "solo": False, "source": 0,
        "physicalConnected": False, "capturePort": "", "playbackPort": "", "low": -12, "mid": 0, "high": 12,
    }.items():
        request(base, "PUT", f"/api/channels/1/{control}", 503, {"value": value})
        request(base, "PUT", f"/api/channels/0/{control}", 400, {"value": value})
    request(base, "PUT", "/api/channels/1/gain", 400, {"value": 2.01})
    request(base, "PUT", "/api/channels/1/gain", 400, raw="{")
    request(base, "PUT", "/api/channels/1/unknown", 404, {"value": 0})
    request(base, "GET", "/api/channels/1/unknown", 404)
    request(base, "GET", "/api/status/ws", 400)
    request(base, "GET", "/api/nonexistent", 404)
    request(base, "GET", "/missing.js", 404)
    assert websocket(base, "/api/status/ws", 101) is None
    payload = websocket(base, "/api/status/ws?configuration=1&delta=1", 101, f"http://{base.netloc}")
    assert payload["configuration"]["effectRackLimit"] == settings["effectRackLimit"]
    assert {"audio", "presets", "runtime"} <= payload["configuration"].keys()
    websocket(base, "/api/status/ws", 403, "http://example.invalid")
    check_worker_subscription(base)
    if options.web:
        index = request(base, "GET", "/", 200)
        for view in ("/mixer", "/mixer/patchbay", "/effects", "/effects/patchbay", "/presets", "/status", "/settings"):
            assert request(base, "GET", view, 200) == index
        asset = re.search(rb'src="(/assets/[^"]+)"', index)
        assert asset, "The React entry asset was missing from index.html"
        assert request(base, "GET", asset[1].decode(), 200)
        request(base, "GET", "/unknown-view", 404)
    print("Offline API contract passed")


if __name__ == "__main__":
    main()
