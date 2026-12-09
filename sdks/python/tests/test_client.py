"""Limits, errors, timeouts and malformed input, against a scripted bus."""

import asyncio
import json
import os
import sys
import tempfile
import unittest
import uuid
from unittest import mock

import brok_sdk

TOKEN = "secret-token-for-tests"


def encode(frame):
    body = json.dumps(frame).encode()
    return len(body).to_bytes(4, "big") + body


def event(topic, payload=None, **extra):
    return {"type": "event", "event": {"id": str(uuid.uuid4()), "topic": topic, "timestamp_ms": 1,
                                       "payload": payload, **extra}}


WELCOME = {"type": "welcome", "protocol": 1, "session_id": str(uuid.uuid4()), "identity": "test",
           "context": {"workspace_root": "/work", "settings": {"a": 1},
                       "members": [{"id": "api", "root": "/api", "has_brokspace": True}]}}


class FakeBus:
    """A Unix socket server, or a named pipe on Windows."""

    async def start(self):
        self.connections = asyncio.Queue()

        def accept(reader, writer):
            self.connections.put_nowait((reader, writer))

        if sys.platform == "win32":
            self.endpoint = rf"\\.\pipe\brok-test-{uuid.uuid4().hex}"
            loop = asyncio.get_running_loop()

            def protocol():
                return asyncio.StreamReaderProtocol(asyncio.StreamReader(), accept)

            self.servers = await loop.start_serving_pipe(protocol, self.endpoint)
        else:
            self.folder = tempfile.TemporaryDirectory()
            self.endpoint = os.path.join(self.folder.name, "bus.sock")
            self.servers = [await asyncio.start_unix_server(accept, self.endpoint)]

    async def accept(self):
        self.reader, self.writer = await asyncio.wait_for(self.connections.get(), 10)
        return await self.receive()

    async def receive(self):
        length = int.from_bytes(await asyncio.wait_for(self.reader.readexactly(4), 10), "big")
        return json.loads(await asyncio.wait_for(self.reader.readexactly(length), 10))

    async def send(self, *frames):
        self.writer.write(b"".join(encode(f) for f in frames))
        await self.writer.drain()

    async def send_bytes(self, data):
        self.writer.write(data)
        await self.writer.drain()

    def close(self):
        if hasattr(self, "writer"):
            self.writer.close()
        for server in self.servers:
            server.close()
        if hasattr(self, "folder"):
            self.folder.cleanup()


class ClientTest(unittest.IsolatedAsyncioTestCase):
    async def asyncSetUp(self):
        self.bus = FakeBus()
        await self.bus.start()
        self.client = None

    async def asyncTearDown(self):
        if self.client:
            await self.client.close()
        self.bus.close()

    def connecting(self, **options):
        async def run():
            return await brok_sdk.connect(self.bus.endpoint, TOKEN, "test", "1.0.0", **options)

        return asyncio.ensure_future(run())

    async def join(self, **options):
        task = self.connecting(**options)
        self.hello = await self.bus.accept()
        await self.bus.send(WELCOME)
        self.client = await task
        return self.client

    async def next_event(self):
        return await asyncio.wait_for(self.client.receive(), 10)

    async def test_handshake(self):
        client = await self.join()
        self.assertEqual(self.hello, {"type": "hello", "protocol": 1, "name": "test", "version": "1.0.0",
                                      "token": TOKEN})
        self.assertEqual(client.identity, "test")
        self.assertEqual(client.context.settings, {"a": 1})
        self.assertEqual(client.context.members, (brok_sdk.Member("api", "/api", True),))
        self.assertNotIn(TOKEN, repr(client) + repr(vars(client)))

    async def test_refused_handshake(self):
        task = self.connecting()
        await self.bus.accept()
        await self.bus.send({"type": "error", "code": "unauthorized", "message": "invalid session token"})
        with self.assertRaises(brok_sdk.RejectedError) as caught:
            await task
        self.assertEqual(caught.exception.code, "unauthorized")
        self.assertNotIn(TOKEN, str(caught.exception))

    async def test_unexpected_handshake_answer(self):
        task = self.connecting()
        await self.bus.accept()
        await self.bus.send(event("a:b"))
        with self.assertRaises(brok_sdk.HandshakeError):
            await task

    async def test_closed_during_handshake(self):
        task = self.connecting()
        await self.bus.accept()
        self.bus.writer.close()
        with self.assertRaises(brok_sdk.ClosedError):
            await task

    async def test_silent_bus_times_out(self):
        with mock.patch("brok_sdk._client._HANDSHAKE_SECONDS", 0.2):
            task = self.connecting()
            await self.bus.accept()
            with self.assertRaises(brok_sdk.BrokTimeoutError):
                await task

    async def test_missing_environment(self):
        with mock.patch.dict(os.environ, {}, clear=True):
            with self.assertRaises(brok_sdk.MissingEnvError) as caught:
                brok_sdk.connect_from_env("test", "1.0.0")
        self.assertEqual(caught.exception.name, "BROK_ENDPOINT")

    async def check_malformed(self, data):
        await self.join()
        with self.assertLogs("brok_sdk", "WARNING"):
            await self.bus.send_bytes(data)
            self.assertIsNone(await self.next_event())
        self.assertIsInstance(self.client.close_reason, brok_sdk.ProtocolError)
        with self.assertRaises(brok_sdk.ClosedError):
            await self.client.publish("a:b")

    async def test_oversized_frame(self):
        await self.check_malformed((brok_sdk.MAX_FRAME_BYTES + 1).to_bytes(4, "big"))

    async def test_not_json(self):
        await self.check_malformed(b"\0\0\0\x05{oops")

    async def test_not_utf8(self):
        await self.check_malformed(b"\0\0\0\x03\"\xff\"")

    async def test_nan(self):
        await self.check_malformed(b"\0\0\0\x03NaN")

    async def test_deeply_nested(self):
        body = b"[" * 200_000
        await self.check_malformed(len(body).to_bytes(4, "big") + body)

    async def test_unknown_frame_type(self):
        await self.check_malformed(encode({"type": "goodbye"}))

    async def test_invalid_event(self):
        await self.check_malformed(encode(event("Not A Topic")))

    async def test_event_without_id(self):
        await self.check_malformed(encode({"type": "event", "event": {"topic": "a:b", "timestamp_ms": 1}}))

    async def test_invalid_topics_are_not_sent(self):
        client = await self.join()
        for topic in ("", "a", "A:b", "a:b\n", "a:*", "a:" + "b" * 127):
            with self.assertRaises(brok_sdk.TopicError, msg=topic):
                await client.publish(topic)
        for pattern in ("*:a", "a*", "a:b*c"):
            with self.assertRaises(brok_sdk.TopicError, msg=pattern):
                await client.subscribe(pattern)
        await client.subscribe("*", "a:*", "a:b.*", "a:b")
        self.assertEqual((await self.bus.receive())["patterns"], ["*", "a:*", "a:b.*", "a:b"])

    async def test_unwritable_payloads_keep_the_connection(self):
        client = await self.join()
        for payload in ("x" * brok_sdk.MAX_FRAME_BYTES, float("nan"), object(), "\ud800"):
            with self.assertRaises(brok_sdk.PayloadError):
                await client.publish("a:b", payload)
        sent = await client.publish("a:b", {"ok": True})
        self.assertEqual((await self.bus.receive())["event"]["id"], sent)

    async def test_request_and_reply(self):
        client = await self.join()
        task = asyncio.create_task(
            client.request("index:search", {"query": "q"}, timeout=10, reply_topic="index:search.result"))
        request = (await self.bus.receive())["event"]
        await self.bus.send(
            event("a:progress", correlation_id=request["id"]),
            event("a:other", 1),
            event("index:search.result", 2, correlation_id=request["id"], source="brok"),
        )
        reply = await task
        self.assertEqual((reply.payload, reply.source, reply.correlation_id), (2, "brok", request["id"]))
        # Replies never reach the inbox.
        self.assertEqual((await self.next_event()).payload, 1)

    async def test_request_timeout_and_late_reply(self):
        client = await self.join()
        task = asyncio.create_task(client.request("a:ask", timeout=0.05))
        request = (await self.bus.receive())["event"]
        with self.assertRaises(brok_sdk.BrokTimeoutError):
            await task
        await self.bus.send(event("a:late", correlation_id=request["id"]))
        self.assertEqual((await self.next_event()).topic, "a:late")

    async def test_rejected_request(self):
        client = await self.join()
        task = asyncio.create_task(client.request("a:ask", timeout=10))
        request = (await self.bus.receive())["event"]
        await self.bus.send({"type": "error", "code": "forbidden", "message": "no",
                             "correlation_id": request["id"]})
        with self.assertRaises(brok_sdk.RejectedError):
            await task

    async def test_closed_while_waiting(self):
        client = await self.join()
        replies = await client.open_request("a:ask")
        request = (await self.bus.receive())["event"]
        await self.bus.send(event("a:one", correlation_id=request["id"]))
        self.bus.writer.close()
        # What arrived is still delivered, then the end.
        self.assertEqual((await replies.next(10)).topic, "a:one")
        with self.assertRaises(brok_sdk.ClosedError):
            await replies.next(10)
        self.assertIsNone(await self.next_event())
        self.assertIsNone(client.close_reason)

    async def test_other_errors_do_not_stop_the_shard(self):
        await self.join()
        with self.assertLogs("brok_sdk", "WARNING"):
            await self.bus.send({"type": "error", "code": "forbidden", "message": "no"}, WELCOME, event("a:b"))
            self.assertEqual((await self.next_event()).topic, "a:b")

    async def test_shutdown_is_the_last_event(self):
        client = await self.join()
        await self.bus.send(event("system:shutdown", {"reason": "test"}), event("a:after"))
        self.assertEqual([e.topic async for e in client], ["system:shutdown"])
        # The connection is still open for a last word.
        await client.publish("a:bye")
        self.assertEqual((await self.bus.receive())["event"]["topic"], "a:bye")

    async def test_a_full_inbox_loses_nothing(self):
        await self.join(inbox_capacity=4)
        sending = asyncio.create_task(self.bus.send(*(event("a:b", n) for n in range(2000))))
        await asyncio.sleep(0.05)
        received = [(await self.next_event()).payload for _ in range(2000)]
        await sending
        self.assertEqual(received, list(range(2000)))


if __name__ == "__main__":
    unittest.main()
