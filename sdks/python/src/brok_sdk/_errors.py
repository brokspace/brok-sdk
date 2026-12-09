"""Errors raised by the SDK. All of them are a `BrokError`.

Connecting may also raise `OSError` (no bus at the endpoint, for instance).
"""


class BrokError(Exception):
    """Base class of every error of this SDK."""


class MissingEnvError(BrokError):
    """A variable `brok run` sets is missing."""

    def __init__(self, name: str) -> None:
        super().__init__(f"environment variable {name} is not set; is this shard running under `brok run`?")
        self.name = name


class HandshakeError(BrokError):
    """The bus answered the handshake with something unexpected."""


class RejectedError(BrokError):
    """The bus refused the connection or a published event."""

    def __init__(self, code: str, message: str) -> None:
        super().__init__(f"bus rejected request ({code}): {message}")
        self.code = code
        self.message = message


class ClosedError(BrokError):
    """The connection to the bus is closed."""

    def __init__(self, message: str = "connection to the bus is closed") -> None:
        super().__init__(message)


class BrokTimeoutError(BrokError, TimeoutError):
    """The bus or a reply did not arrive in time."""


class ProtocolError(BrokError):
    """The bus sent a frame this SDK cannot accept; the connection is closed."""


class TopicError(BrokError, ValueError):
    """A topic or topic pattern is not valid."""


class PayloadError(BrokError, ValueError):
    """An event cannot be written: not JSON, or larger than one frame."""
