// Errors of the SDK. All of them are a BrokError. Connecting may also reject with
// the error of Node (no bus at the endpoint, for instance).

/** Base class of every error of this SDK. */
export class BrokError extends Error {
    constructor(message: string) {
        super(message);
        this.name = new.target.name;
    }
}

/** A variable `brok run` sets is missing. */
export class MissingEnvError extends BrokError {
    constructor(readonly variable: string) {
        super(`environment variable ${variable} is not set; is this shard running under \`brok run\`?`);
    }
}

/** The bus answered the handshake with something unexpected. */
export class HandshakeError extends BrokError {}

export type ErrorCode = 'unauthorized' | 'forbidden' | 'invalid_frame' | 'protocol_mismatch' | 'internal';

/** The bus refused the connection or a published event. */
export class RejectedError extends BrokError {
    constructor(
        readonly code: ErrorCode,
        readonly reason: string,
    ) {
        super(`bus rejected request (${code}): ${reason}`);
    }
}

/** The connection to the bus is closed. */
export class ClosedError extends BrokError {
    constructor() {
        super('connection to the bus is closed');
    }
}

/** The bus or a reply did not arrive in time. */
export class BrokTimeoutError extends BrokError {}

/** The bus sent a frame this SDK cannot accept; the connection is closed. */
export class ProtocolError extends BrokError {}

/** A topic or topic pattern is not valid. */
export class TopicError extends BrokError {}

/** An event cannot be written: not JSON, or larger than one frame. */
export class PayloadError extends BrokError {}
