"""The Python shard the conformance suite tests (conformance/README.md).

Standard library only. `Bus` is all a shard needs: a Unix socket on Linux and
macOS, a named pipe on Windows (docs/protocol.md).
"""
import json
import os
import socket
import struct
import sys
import time
import uuid

MAX_FRAME_BYTES = 16 * 1024 * 1024


class Bus:
    """Length prefixed JSON frames. One thread: it reads, then writes."""

    def __init__(self, endpoint):
        if os.name == "nt":
            pipe = open_pipe(endpoint)
            self._read, self._write = pipe.read, pipe.write
        else:
            connection = socket.socket(socket.AF_UNIX)
            connection.connect(endpoint)
            self._read, self._write = connection.recv, connection.send

    def send(self, frame):
        data = json.dumps(frame).encode()
        rest = memoryview(struct.pack(">I", len(data)) + data)
        while rest:
            rest = rest[self._write(rest):]

    def receive(self):
        """The next frame, or None when the bus closed the connection."""
        head = self._exactly(4)
        if head is None:
            return None
        length = struct.unpack(">I", head)[0]
        if length > MAX_FRAME_BYTES:
            raise ValueError(f"the bus announced a frame of {length} bytes")
        body = self._exactly(length)
        return None if body is None else json.loads(body)

    def _exactly(self, length):
        data = bytearray()
        while len(data) < length:
            try:
                chunk = self._read(min(length - len(data), 65536))
            except OSError:
                return None  # a closed pipe or a reset socket
            if not chunk:
                return None
            data += chunk
        return bytes(data)

    def publish(self, topic, payload, reply_to=None):
        event = {"id": str(uuid.uuid4()), "topic": topic, "timestamp_ms": int(time.time() * 1000), "payload": payload}
        if reply_to:
            event["correlation_id"] = reply_to
        self.send({"type": "publish", "event": event})
        return event["id"]


def open_pipe(name):
    """A Windows named pipe, waiting while every instance is busy."""
    deadline = time.monotonic() + 5
    while True:
        try:
            return open(name, "r+b", buffering=0)
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.02)


def main():
    bus = Bus(os.environ["BROK_ENDPOINT"])
    bus.send({"type": "hello", "protocol": 1, "name": os.environ["BROK_SHARD_NAME"], "version": "0.1.0",
              "token": os.environ["BROK_TOKEN"]})
    welcome = bus.receive()
    if not welcome or welcome["type"] != "welcome":
        sys.exit(f"the bus refused the connection: {welcome and welcome.get('message')}")
    bus.send({"type": "subscribe", "patterns": ["conformance:*"]})

    searches = {}  # search event id -> id of the request it answers
    while (frame := bus.receive()) is not None:
        if frame["type"] == "error":
            print(f"bus error: {frame['message']}", file=sys.stderr, flush=True)
        if frame["type"] != "event":
            continue
        event = frame["event"]
        topic, payload = event["topic"], event.get("payload")
        if topic == "system:shutdown":
            return
        if event.get("correlation_id") in searches:
            request = searches.pop(event["correlation_id"])
            bus.publish("conformance:search.result", {"paths": [hit["path"] for hit in payload["hits"]]}, request)
        elif topic == "conformance:context":
            context = welcome["context"]
            bus.publish("conformance:context.result", {
                "identity": welcome["identity"],
                "workspace_root": context["workspace_root"],
                "settings": context.get("settings"),
            }, event["id"])
        elif topic == "conformance:echo":
            bus.publish("conformance:echo.result", payload, event["id"])
        elif topic == "conformance:search":
            searches[bus.publish("index:search", {"query": payload["query"], "limit": 3})] = event["id"]


if __name__ == "__main__":
    main()
