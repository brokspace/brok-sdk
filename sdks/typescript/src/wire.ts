// The wire format of protocol 1 (docs/protocol.md): topics, frames and events.
import { type ErrorCode, PayloadError, ProtocolError, TopicError } from './errors.js';

/** Version of the wire protocol this SDK speaks. */
export const PROTOCOL_VERSION = 1;

/** Largest frame, in bytes of JSON, in either direction. */
export const MAX_FRAME_BYTES = 16 * 1024 * 1024;

/** A message on the bus. `source` is set by the bus, so it can be trusted; `payload` cannot. */
export interface BusEvent {
    readonly id: string;
    readonly topic: string;
    readonly timestampMs: number;
    // Anything the publisher sent: check it before use.
    readonly payload: any;
    readonly correlationId?: string;
    readonly source: string;
}

/** A Meta Workspace member. */
export interface Member {
    readonly id: string;
    readonly root: string;
    readonly hasBrokspace: boolean;
}

/** What the runtime hands over in the `welcome`. */
export interface Context {
    readonly workspaceRoot: string;
    readonly settings: any;
    readonly llm: any;
    readonly members: readonly Member[];
}

export type ServerFrame =
    | { type: 'welcome'; identity: string; context: Context }
    | { type: 'event'; event: BusEvent }
    | { type: 'error'; code: ErrorCode; message: string; correlationId?: string };

const TOPIC = /^[a-z0-9._-]+:[a-z0-9._-]+$/;
const PREFIX = /^[a-z0-9._-]+:[a-z0-9._-]*\*$/;
const UUID = /^[0-9a-f]{8}(-?)[0-9a-f]{4}\1[0-9a-f]{4}\1[0-9a-f]{4}\1[0-9a-f]{12}$/i;
const ERROR_CODES: readonly string[] = ['unauthorized', 'forbidden', 'invalid_frame', 'protocol_mismatch', 'internal'];

const isTopic = (value: unknown): value is string =>
    typeof value === 'string' && value.length <= 128 && TOPIC.test(value);

export function checkTopic(topic: string): string {
    if (!isTopic(topic)) {
        throw new TopicError(
            `invalid topic ${JSON.stringify(topic)}: expected \`namespace:name\`, at most 128 characters of a-z 0-9 - _ .`,
        );
    }
    return topic;
}

export function checkPattern(pattern: string): string {
    if (pattern === '*' || (typeof pattern === 'string' && PREFIX.test(pattern))) return pattern;
    return checkTopic(pattern);
}

/** The frame with its length prefix. */
export function encodeFrame(frame: object): Buffer {
    let body: Buffer;
    try {
        body = Buffer.from(JSON.stringify(frame));
    } catch (error) {
        throw new PayloadError(`the payload cannot be written as JSON: ${(error as Error).message}`);
    }
    if (body.length > MAX_FRAME_BYTES) {
        throw new PayloadError(`a frame of ${body.length} bytes is over the limit of ${MAX_FRAME_BYTES}`);
    }
    const head = Buffer.alloc(4);
    head.writeUInt32BE(body.length);
    return Buffer.concat([head, body]);
}

// The frame itself is left out of the message: it may hold private data.
function require(condition: boolean, what: string): asserts condition {
    if (!condition) throw new ProtocolError(`the bus sent an invalid frame: ${what}`);
}

const isObject = (value: unknown): value is Record<string, unknown> =>
    typeof value === 'object' && value !== null && !Array.isArray(value);

function uuid(value: unknown, what: string): string {
    require(typeof value === 'string' && UUID.test(value), `${what} is not a UUID`);
    const d = value.replaceAll('-', '').toLowerCase();
    return `${d.slice(0, 8)}-${d.slice(8, 12)}-${d.slice(12, 16)}-${d.slice(16, 20)}-${d.slice(20)}`;
}

const optionalUuid = (value: unknown, what: string): string | undefined =>
    value === undefined || value === null ? undefined : uuid(value, what);

const isUnsigned = (value: unknown): value is number => Number.isInteger(value) && (value as number) >= 0;

function event(value: unknown): BusEvent {
    require(isObject(value), '`event` is not an object');
    const { topic, timestamp_ms: timestampMs, source = '', payload = null } = value;
    require(isTopic(topic), 'invalid topic');
    require(isUnsigned(timestampMs), 'invalid `timestamp_ms`');
    require(typeof source === 'string', '`source` is not a string');
    return {
        id: uuid(value.id, '`id`'),
        topic,
        timestampMs,
        payload,
        correlationId: optionalUuid(value.correlation_id, '`correlation_id`'),
        source,
    };
}

function context(value: unknown): Context {
    require(isObject(value), '`context` is not an object');
    const { workspace_root: workspaceRoot, settings = null, llm = null, members = [] } = value;
    require(typeof workspaceRoot === 'string', 'no `workspace_root`');
    require(Array.isArray(members), '`members` is not a list');
    return {
        workspaceRoot,
        settings,
        llm,
        members: members.map((member: unknown) => {
            require(isObject(member), 'invalid member');
            const { id, root, has_brokspace: hasBrokspace } = member;
            require(
                typeof id === 'string' && typeof root === 'string' && typeof hasBrokspace === 'boolean',
                'invalid member',
            );
            return { id, root, hasBrokspace };
        }),
    };
}

const utf8 = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true });

/** Reads the body of a frame. Unknown fields are ignored. */
export function decodeFrame(body: Buffer): ServerFrame {
    let frame: unknown;
    try {
        frame = JSON.parse(utf8.decode(body));
    } catch {
        throw new ProtocolError('the bus sent a frame that is not valid JSON');
    }
    require(isObject(frame), 'not an object');
    switch (frame.type) {
        case 'event':
            return { type: 'event', event: event(frame.event) };
        case 'error': {
            const { code, message } = frame;
            require(typeof code === 'string' && ERROR_CODES.includes(code), 'unknown error code');
            require(typeof message === 'string', 'an error without a message');
            const correlationId = optionalUuid(frame.correlation_id, '`correlation_id`');
            return { type: 'error', code: code as ErrorCode, message, correlationId };
        }
        case 'welcome': {
            require(isUnsigned(frame.protocol), 'invalid `protocol`');
            require(typeof frame.identity === 'string', 'no `identity`');
            uuid(frame.session_id, '`session_id`');
            return { type: 'welcome', identity: frame.identity, context: context(frame.context) };
        }
        default:
            throw new ProtocolError('the bus sent an invalid frame: unknown frame type');
    }
}

/** Cuts a byte stream into frame bodies, refusing a length over the limit before buffering it. */
export class FrameReader {
    private chunks: Buffer[] = [];
    private buffered = 0;

    push(chunk: Buffer): void {
        this.chunks.push(chunk);
        this.buffered += chunk.length;
    }

    next(): Buffer | undefined {
        if (this.buffered < 4) return undefined;
        if (this.chunks[0]!.length < 4) this.chunks = [Buffer.concat(this.chunks)];
        const length = this.chunks[0]!.readUInt32BE(0);
        if (length > MAX_FRAME_BYTES) throw new ProtocolError(`the bus announced a frame of ${length} bytes`);
        const end = 4 + length;
        if (this.buffered < end) return undefined;
        // Joined only once the whole frame arrived, so large frames stay cheap.
        const all = this.chunks.length === 1 ? this.chunks[0]! : Buffer.concat(this.chunks);
        this.chunks = [all.subarray(end)];
        this.buffered = all.length - end;
        return all.subarray(4, end);
    }
}
