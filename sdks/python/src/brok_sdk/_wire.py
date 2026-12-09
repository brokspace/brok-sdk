"""The wire format of protocol 1 (docs/protocol.md): topics, frames and events."""

import json
import math
import re
from dataclasses import dataclass
from typing import Any, Dict, List, Optional, Tuple

from ._errors import PayloadError, ProtocolError, TopicError

PROTOCOL_VERSION = 1
"""Version of the wire protocol this SDK speaks."""

MAX_FRAME_BYTES = 16 * 1024 * 1024
"""Largest frame, in bytes of JSON, in either direction."""

_TOPIC = re.compile(r"[a-z0-9._-]+:[a-z0-9._-]+")
_PREFIX = re.compile(r"[a-z0-9._-]+:[a-z0-9._-]*\*")
_UUID = re.compile(r"[0-9a-fA-F]{8}(-?)[0-9a-fA-F]{4}\1[0-9a-fA-F]{4}\1[0-9a-fA-F]{4}\1[0-9a-fA-F]{12}")
_ERROR_CODES = frozenset({"unauthorized", "forbidden", "invalid_frame", "protocol_mismatch", "internal"})


@dataclass(frozen=True)
class Event:
    """A message on the bus. `source` is set by the bus, so it can be trusted; `payload` cannot."""

    id: str
    topic: str
    timestamp_ms: int
    payload: Any = None
    correlation_id: Optional[str] = None
    source: str = ""


@dataclass(frozen=True)
class Member:
    """A Meta Workspace member."""

    id: str
    root: str
    has_brokspace: bool


@dataclass(frozen=True)
class Context:
    """What the runtime hands over in the `welcome`."""

    workspace_root: str
    settings: Any = None
    llm: Any = None
    members: Tuple[Member, ...] = ()


@dataclass(frozen=True)
class Welcome:
    identity: str
    session_id: str
    context: Context


@dataclass(frozen=True)
class ErrorFrame:
    code: str
    message: str
    correlation_id: Optional[str]


def check_topic(topic: Any) -> str:
    if not isinstance(topic, str) or len(topic) > 128 or not _TOPIC.fullmatch(topic):
        raise TopicError(f"invalid topic {topic!r}: expected `namespace:name`, at most 128 characters of a-z 0-9 - _ .")
    return topic


def check_pattern(pattern: Any) -> str:
    if isinstance(pattern, str) and (pattern == "*" or _PREFIX.fullmatch(pattern)):
        return pattern
    return check_topic(pattern)


def encode_frame(frame: Dict[str, Any]) -> bytes:
    """The frame with its length prefix."""
    try:
        body = json.dumps(frame, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode("utf-8")
    except (TypeError, ValueError, OverflowError, RecursionError) as error:
        raise PayloadError(f"the payload cannot be written as JSON: {error}") from None
    if len(body) > MAX_FRAME_BYTES:
        raise PayloadError(f"a frame of {len(body)} bytes is over the limit of {MAX_FRAME_BYTES}")
    return len(body).to_bytes(4, "big") + body


def _finite(text: str) -> float:
    number = float(text)
    if not math.isfinite(number):
        raise ValueError("number out of range")
    return number


def _no_constant(name: str) -> None:
    raise ValueError(f"{name} is not JSON")


def _require(condition: bool, what: str) -> None:
    if not condition:
        # The frame itself is left out: it may hold private data.
        raise ProtocolError(f"the bus sent an invalid frame: {what}")


def _uuid(value: Any, what: str) -> str:
    _require(isinstance(value, str) and _UUID.fullmatch(value) is not None, f"{what} is not a UUID")
    digits = value.replace("-", "").lower()
    return f"{digits[:8]}-{digits[8:12]}-{digits[12:16]}-{digits[16:20]}-{digits[20:]}"


def _optional_uuid(value: Any, what: str) -> Optional[str]:
    return None if value is None else _uuid(value, what)


def _integer(value: Any, bits: int) -> bool:
    return isinstance(value, int) and not isinstance(value, bool) and 0 <= value < 2**bits


def _event(value: Any) -> Event:
    _require(isinstance(value, dict), "`event` is not an object")
    topic = value.get("topic")
    try:
        check_topic(topic)
    except TopicError:
        _require(False, "invalid topic")
    _require(_integer(value.get("timestamp_ms"), 64), "invalid `timestamp_ms`")
    source = value.get("source", "")
    _require(isinstance(source, str), "`source` is not a string")
    return Event(
        id=_uuid(value.get("id"), "`id`"),
        topic=topic,
        timestamp_ms=value["timestamp_ms"],
        payload=value.get("payload"),
        correlation_id=_optional_uuid(value.get("correlation_id"), "`correlation_id`"),
        source=source,
    )


def _context(value: Any) -> Context:
    _require(isinstance(value, dict), "`context` is not an object")
    _require(isinstance(value.get("workspace_root"), str), "no `workspace_root`")
    raw = value.get("members", [])
    _require(isinstance(raw, list), "`members` is not a list")
    members: List[Member] = []
    for member in raw:
        _require(
            isinstance(member, dict)
            and isinstance(member.get("id"), str)
            and isinstance(member.get("root"), str)
            and isinstance(member.get("has_brokspace"), bool),
            "invalid member",
        )
        members.append(Member(member["id"], member["root"], member["has_brokspace"]))
    return Context(value["workspace_root"], value.get("settings"), value.get("llm"), tuple(members))


def decode_frame(body: bytes) -> Any:
    """An `Event`, `Welcome` or `ErrorFrame`. Unknown fields are ignored."""
    try:
        frame = json.loads(body.decode("utf-8"), parse_float=_finite, parse_constant=_no_constant)
    except (ValueError, RecursionError):
        raise ProtocolError("the bus sent a frame that is not valid JSON") from None
    _require(isinstance(frame, dict), "not an object")
    kind = frame.get("type")
    if kind == "event":
        return _event(frame.get("event"))
    if kind == "error":
        code, message = frame.get("code"), frame.get("message")
        _require(isinstance(code, str) and code in _ERROR_CODES, "unknown error code")
        _require(isinstance(message, str), "an error without a message")
        return ErrorFrame(code, message, _optional_uuid(frame.get("correlation_id"), "`correlation_id`"))
    if kind == "welcome":
        _require(_integer(frame.get("protocol"), 32), "invalid `protocol`")
        _require(isinstance(frame.get("identity"), str), "no `identity`")
        return Welcome(frame["identity"], _uuid(frame.get("session_id"), "`session_id`"), _context(frame.get("context")))
    _require(False, "unknown frame type")
