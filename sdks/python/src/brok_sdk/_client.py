"""The asyncio client of the bus. It follows the Rust SDK on limits and errors."""

import asyncio
import logging
import os
import sys
import time
import uuid
from collections import deque
from typing import Any, AsyncIterator, Deque, Dict, Generator, Optional, Tuple

from ._errors import (
    BrokError,
    BrokTimeoutError,
    ClosedError,
    HandshakeError,
    MissingEnvError,
    ProtocolError,
    RejectedError,
)
from ._wire import (
    MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
    Context,
    ErrorFrame,
    Event,
    Welcome,
    check_pattern,
    check_topic,
    decode_frame,
    encode_frame,
)

_log = logging.getLogger("brok_sdk")

_HANDSHAKE_SECONDS = 5.0
_CLOSE_SECONDS = 1.0
_INBOX_EVENTS = 256
_INBOX_BYTES = 2 * MAX_FRAME_BYTES
_REPLY_EVENTS = 64
_READ_BUFFER = 1024 * 1024


class _Queue:
    """A queue bounded by count and bytes. A full queue holds the producer back."""

    def __init__(self, capacity: int, budget: int) -> None:
        self._capacity = max(capacity, 1)
        self._budget = budget
        self._items: Deque[Tuple[Any, int]] = deque()
        self._bytes = 0
        self._changed = asyncio.Condition()
        self._ended = False

    @property
    def waiting(self) -> bool:
        return bool(self._items) or self._ended

    async def put(self, item: Any, size: int = 0) -> None:
        """Waits for room. Drops the item once the queue ended."""
        size = min(size, self._budget)
        async with self._changed:
            await self._changed.wait_for(
                lambda: self._ended or (len(self._items) < self._capacity and self._bytes + size <= self._budget)
            )
            if not self._ended:
                self._items.append((item, size))
                self._bytes += size
                self._changed.notify_all()

    async def get(self) -> Any:
        """The next item, or None once the queue ended and is empty."""
        async with self._changed:
            await self._changed.wait_for(lambda: self.waiting)
            if not self._items:
                return None
            item, size = self._items.popleft()
            self._bytes -= size
            self._changed.notify_all()
            return item

    async def end(self) -> None:
        """No more items; what is queued can still be taken."""
        async with self._changed:
            self._ended = True
            self._changed.notify_all()


async def _read_frame(reader: asyncio.StreamReader) -> Optional[Tuple[Any, int]]:
    """The next frame and its size, or None when the connection closed."""
    try:
        length = int.from_bytes(await reader.readexactly(4), "big")
        if length > MAX_FRAME_BYTES:
            raise ProtocolError(f"the bus announced a frame of {length} bytes")
        body = await reader.readexactly(length)
    except (asyncio.IncompleteReadError, OSError):
        return None  # the end of the stream, a broken pipe or a reset socket
    return decode_frame(body), length


async def _open(endpoint: str) -> Tuple[asyncio.StreamReader, asyncio.StreamWriter]:
    if sys.platform != "win32":
        return await asyncio.open_unix_connection(endpoint, limit=_READ_BUFFER)
    loop = asyncio.get_running_loop()
    if not hasattr(loop, "create_pipe_connection"):
        raise BrokError("a named pipe needs the default (proactor) event loop of Windows")
    reader = asyncio.StreamReader(limit=_READ_BUFFER)
    protocol = asyncio.StreamReaderProtocol(reader)
    # asyncio retries while every instance of the pipe is busy; the caller bounds it.
    transport, _ = await loop.create_pipe_connection(lambda: protocol, endpoint)
    return reader, asyncio.StreamWriter(transport, protocol, reader, loop)


async def _close_writer(writer: asyncio.StreamWriter) -> None:
    writer.close()
    try:
        await asyncio.wait_for(writer.wait_closed(), _CLOSE_SECONDS)
    except asyncio.TimeoutError:
        writer.transport.abort()  # the bus stopped reading
    except OSError:
        pass


class Replies:
    """Every reply to one request, in order. Close it when done (or use `async with`)."""

    def __init__(self, request_id: str, pending: Dict[str, "_Queue"]) -> None:
        self.request_id = request_id
        self._pending = pending
        self._queue = _Queue(_REPLY_EVENTS, 0)

    async def next(self, timeout: Optional[float] = None) -> Event:
        """The next reply.

        Raises `BrokTimeoutError` after `timeout` seconds, `RejectedError` when the bus refused the request and
        `ClosedError` when the connection closed.
        """
        if timeout is None or self._queue.waiting:
            item = await self._queue.get()
        else:
            try:
                item = await asyncio.wait_for(self._queue.get(), max(timeout, 0))
            except asyncio.TimeoutError:
                raise BrokTimeoutError("timed out waiting for a reply") from None
        if item is None:
            raise ClosedError()
        if isinstance(item, ErrorFrame):
            raise RejectedError(item.code, item.message)
        return item

    async def close(self) -> None:
        """Forgets the request: later replies arrive like any other event."""
        self._pending.pop(self.request_id, None)
        await self._queue.end()

    async def __aenter__(self) -> "Replies":
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.close()


class BrokClient:
    """A session on the bus. Create it with `connect_from_env` or `connect`.

    Keep taking events (`async for event in client`) while the shard runs: a full inbox (256 events or 32 MiB)
    stops reading from the bus, which also holds back replies. Handle slow work in its own task.
    """

    def __init__(
        self,
        reader: asyncio.StreamReader,
        writer: asyncio.StreamWriter,
        welcome: Welcome,
        inbox_capacity: int,
    ) -> None:
        self.identity: str = welcome.identity
        """The authenticated name of this session."""
        self.context: Context = welcome.context
        """Workspace root, settings and llm routing."""
        self.close_reason: Optional[BrokError] = None
        """Why the SDK closed the connection, when the bus sent something it cannot accept."""
        self._reader = reader
        self._writer = writer
        self._write_lock = asyncio.Lock()
        self._inbox = _Queue(inbox_capacity, _INBOX_BYTES)
        self._pending: Dict[str, _Queue] = {}
        self._closed = False
        self._reading = asyncio.ensure_future(self._read())

    async def _read(self) -> None:
        try:
            while True:
                received = await _read_frame(self._reader)
                if received is None:
                    break
                await self._route(*received)
        except ProtocolError as error:
            self.close_reason = error
            _log.warning("bus connection failed: %s", error)
            self._writer.close()
        finally:
            self._closed = True
            for queue in list(self._pending.values()):
                await queue.end()
            await self._inbox.end()

    async def _route(self, frame: Any, size: int) -> None:
        if isinstance(frame, Event):
            waiting = self._pending.get(frame.correlation_id) if frame.correlation_id else None
            if waiting is not None:
                await waiting.put(frame)
                return
            await self._inbox.put(frame, size)
            if frame.topic == "system:shutdown":
                await self._inbox.end()  # the last event; replies still arrive
        elif isinstance(frame, ErrorFrame):
            waiting = self._pending.get(frame.correlation_id) if frame.correlation_id else None
            if waiting is not None:
                await waiting.put(frame)
            else:
                _log.warning("bus reported an error (%s): %s", frame.code, frame.message)
        else:
            _log.warning("ignoring an unexpected welcome frame")

    async def _send(self, frame: Dict[str, Any]) -> None:
        data = encode_frame(frame)
        async with self._write_lock:
            if self._closed or self._writer.is_closing():
                raise ClosedError()
            try:
                self._writer.write(data)
                await self._writer.drain()
            except OSError:
                raise ClosedError() from None

    async def subscribe(self, *patterns: str) -> None:
        """Adds subscriptions. Each must be covered by `subscribes_to` of shard.json."""
        await self._send({"type": "subscribe", "patterns": [check_pattern(p) for p in patterns]})

    async def publish(self, topic: str, payload: Any = None, *, correlation_id: Optional[str] = None) -> str:
        """Publishes an event and returns its id. The topic must be allowed by `publishes_to`."""
        event_id = str(uuid.uuid4())
        await self._publish(event_id, topic, payload, correlation_id)
        return event_id

    async def reply(self, request: Event, topic: str, payload: Any = None) -> str:
        """Publishes a reply to `request` and returns its id."""
        return await self.publish(topic, payload, correlation_id=request.id)

    async def _publish(self, event_id: str, topic: str, payload: Any, correlation_id: Optional[str]) -> None:
        event = {
            "id": event_id,
            "topic": check_topic(topic),
            "timestamp_ms": time.time_ns() // 1_000_000,
            "payload": payload,
        }
        if correlation_id is not None:
            event["correlation_id"] = correlation_id
        await self._send({"type": "publish", "event": event})

    async def open_request(self, topic: str, payload: Any = None) -> Replies:
        """Publishes a request and returns its replies, for requests answered by several events."""
        replies = Replies(str(uuid.uuid4()), self._pending)
        self._pending[replies.request_id] = replies._queue
        try:
            await self._publish(replies.request_id, topic, payload, None)
        except BaseException:
            await replies.close()
            raise
        return replies

    async def request(
        self, topic: str, payload: Any = None, *, timeout: float, reply_topic: Optional[str] = None
    ) -> Event:
        """Publishes a request and returns its first reply (the first on `reply_topic`, when given).

        Replies never reach the inbox. See `Replies.next` for the errors.
        """
        async with await self.open_request(topic, payload) as replies:
            deadline = time.monotonic() + timeout
            while True:
                reply = await replies.next(deadline - time.monotonic())
                if reply_topic is None or reply.topic == reply_topic:
                    return reply

    async def receive(self) -> Optional[Event]:
        """The next event of a subscription, or None when the shard should stop.

        `system:shutdown` is the last event returned: exit within 3 seconds of it.
        """
        return await self._inbox.get()

    async def __aiter__(self) -> AsyncIterator[Event]:
        while (event := await self.receive()) is not None:
            yield event

    async def close(self) -> None:
        """Sends what was published and closes the connection."""
        self._closed = True
        await self._inbox.end()
        for queue in list(self._pending.values()):
            await queue.end()
        self._reading.cancel()
        try:
            await self._reading
        except asyncio.CancelledError:
            pass
        await _close_writer(self._writer)

    async def __aenter__(self) -> "BrokClient":
        return self

    async def __aexit__(self, *exc: object) -> None:
        await self.close()


async def _connect(endpoint: str, token: str, name: str, version: str, inbox_capacity: int) -> BrokClient:
    hello = encode_frame(
        {"type": "hello", "protocol": PROTOCOL_VERSION, "name": name, "version": version, "token": token}
    )
    try:
        reader, writer = await asyncio.wait_for(_open(endpoint), _HANDSHAKE_SECONDS)
    except asyncio.TimeoutError:
        raise BrokTimeoutError("timed out connecting to the bus") from None
    try:
        try:
            writer.write(hello)
            await writer.drain()
            received = await asyncio.wait_for(_read_frame(reader), _HANDSHAKE_SECONDS)
        except asyncio.TimeoutError:
            raise BrokTimeoutError("the bus did not answer the handshake in time") from None
        except OSError:
            raise ClosedError() from None
        if received is None:
            raise ClosedError()
        frame = received[0]
        if isinstance(frame, ErrorFrame):
            raise RejectedError(frame.code, frame.message)
        if not isinstance(frame, Welcome):
            raise HandshakeError("the bus did not send a welcome")
    except BaseException:
        writer.close()
        raise
    return BrokClient(reader, writer, frame, inbox_capacity)


class _Connecting:
    """Lets `connect` be awaited or used with `async with`."""

    def __init__(self, *args: Any) -> None:
        self._args = args
        self._client: Optional[BrokClient] = None

    def __await__(self) -> Generator[Any, None, BrokClient]:
        return _connect(*self._args).__await__()

    async def __aenter__(self) -> BrokClient:
        self._client = await self
        return self._client

    async def __aexit__(self, *exc: object) -> None:
        assert self._client is not None
        await self._client.close()


def connect(
    endpoint: str, token: str, name: str, version: str, *, inbox_capacity: int = _INBOX_EVENTS
) -> _Connecting:
    """Connects to the bus at `endpoint`. `await` it, or use it with `async with`.

    `name` and `version` describe the shard; the identity comes from the token.
    """
    return _Connecting(endpoint, token, name, version, inbox_capacity)


def connect_from_env(name: str, version: str, *, inbox_capacity: int = _INBOX_EVENTS) -> _Connecting:
    """`connect` with the variables `brok run` sets (`BROK_ENDPOINT` and `BROK_TOKEN`)."""
    values = []
    for variable in ("BROK_ENDPOINT", "BROK_TOKEN"):
        value = os.environ.get(variable)
        if value is None:
            raise MissingEnvError(variable)
        values.append(value)
    return connect(values[0], values[1], name, version, inbox_capacity=inbox_capacity)
