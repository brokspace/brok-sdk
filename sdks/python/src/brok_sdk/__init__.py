"""Thin SDK for Brokspace shards: a client of the local event bus of `brok`.

    async with brok_sdk.connect_from_env("my-shard", "0.1.0") as client:
        await client.subscribe("file:changed")
        async for event in client:
            ...
"""

from ._client import BrokClient, Replies, connect, connect_from_env
from ._errors import (
    BrokError,
    BrokTimeoutError,
    ClosedError,
    HandshakeError,
    MissingEnvError,
    PayloadError,
    ProtocolError,
    RejectedError,
    TopicError,
)
from ._wire import MAX_FRAME_BYTES, PROTOCOL_VERSION, Context, Event, Member

__version__ = "0.1.0"

__all__ = [
    "MAX_FRAME_BYTES",
    "PROTOCOL_VERSION",
    "BrokClient",
    "BrokError",
    "BrokTimeoutError",
    "ClosedError",
    "Context",
    "Event",
    "HandshakeError",
    "Member",
    "MissingEnvError",
    "PayloadError",
    "ProtocolError",
    "RejectedError",
    "Replies",
    "TopicError",
    "__version__",
    "connect",
    "connect_from_env",
]
