"""Exercise a disposable server through its Unix socket, including restart."""
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import subprocess
import tempfile
import time
from contextlib import contextmanager


@contextmanager
def running(root):
    path = str(root / "epistle.sock")
    proc = subprocess.Popen(["target/debug/epistle-server", "--data", str(root),
                             "--devices", str(root / "devices.json"), "--listen", "unix:" + path])
    try:
        for _ in range(200):
            if proc.poll() is not None:
                raise RuntimeError("server stopped")
            if os.path.exists(path):
                break
            time.sleep(.05)
        yield path
    finally:
        proc.terminate()
        assert proc.wait(timeout=10) == 0


def call(path, token, op="sync", expected=200, version=1, **fields):
    conn = http.client.HTTPConnection("localhost", timeout=5)
    conn.sock = socket.socket(socket.AF_UNIX)
    conn.sock.settimeout(5)
    conn.sock.connect(path)
    conn.request("POST", f"/v{version}/chat", json.dumps(dict(op=op, **fields)),
                 {"Authorization": "Bearer " + token, "Content-Type": "application/json"})
    response = conn.getresponse()
    data = response.read()
    conn.close()
    assert response.status == expected, (response.status, data)
    if expected == 200:
        return json.loads(data)["chats"] if version == 1 else json.loads(data)


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    a, b = secrets.token_hex(32), secrets.token_hex(32)
    (root / "devices.json").write_text(json.dumps({a: "Alice", b: "Bob"}))
    with running(root) as path:
        call(path, "invalid", expected=401)
        call(path, a, "send", chat=1, body="Hello")
        assert call(path, b)[0]["messages"][0]["body"] == "Hello"
        chat = call(path, a, "create", kind="quick", title="Private")[-1]["id"]
        call(path, b, "send", chat=chat, body="No", expected=400)
        call(path, a, "archive", chat=chat, archived=True)
    with running(root) as path:
        assert call(path, a)[-1]["archived"]
        assert len(call(path, b)) == 1
        call(path, a, "delete_quick", chat=chat)
        assert len(call(path, a)) == 1


    with running(root) as path:
        send = dict(op="send", chat=1, body="Retry", request_id="first", version=2)
        call(path, a, **send)  # discard acknowledgement
        original = call(path, b)[0]["messages"][-1]["id"]
    with running(root) as path:
        assert call(path, a, **send)["id"] == original
        assert len(call(path, b)[0]["messages"]) == 2
        call(path, a, expected=409, **dict(send, body="changed"))
        assert call(path, a, **dict(send, request_id="second"))["id"] != original
