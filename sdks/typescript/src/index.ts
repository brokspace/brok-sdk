// Thin SDK for Brokspace shards: a client of the local event bus of `brok`.
// `net` connects to a Unix socket path and to a Windows pipe name alike.
// It follows the Rust SDK on limits and errors.
import { randomUUID } from 'node:crypto';
import { createConnection, type Socket } from 'node:net';

import {
    BrokError,
    BrokTimeoutError,
    ClosedError,
    HandshakeError,
    MissingEnvError,
    ProtocolError,
    RejectedError,
} from './errors.js';
import { Queue } from './queue.js';
import {
    type BusEvent,
    checkPattern,
    checkTopic,
    type Context,
    decodeFrame,
    encodeFrame,
    FrameReader,
    MAX_FRAME_BYTES,
    PROTOCOL_VERSION,
    type ServerFrame,
} from './wire.js';

export * from './errors.js';
export { type BusEvent, type Context, MAX_FRAME_BYTES, type Member, PROTOCOL_VERSION } from './wire.js';

/** Version of this package. */
export const SDK_VERSION = '0.1.0';

const HANDSHAKE_MS = 5000;
const CLOSE_MS = 1000;
const INBOX_EVENTS = 256;
const INBOX_BYTES = 2 * MAX_FRAME_BYTES;
const REPLY_EVENTS = 64;

export interface ConnectOptions {
    /** A Unix socket path, or a pipe name on Windows. */
    endpoint: string;
    /** The session token. A secret. */
    token: string;
    /** Name of the shard, informational: the identity comes from the token. */
    name: string;
    /** Version of the shard, informational. */
    version: string;
    /** Events buffered before the SDK stops reading (default 256, and at most 32 MiB). */
    inboxCapacity?: number;
}

export interface RequestOptions {
    /** How long to wait for the reply, in milliseconds. */
    timeoutMs: number;
    /** Skip replies on other topics, such as progress reports. */
    replyTopic?: string;
}

type Reply = BusEvent | RejectedError;

/** Every reply to one request, in order. Close it when done. */
export class Replies implements AsyncIterable<BusEvent> {
    /** @internal */
    constructor(
        readonly requestId: string,
        private readonly queue: Queue<Reply>,
        private readonly forget: () => void,
    ) {}

    /**
     * The next reply. Rejects with `BrokTimeoutError` after `timeoutMs`, `RejectedError` when the bus refused the
     * request and `ClosedError` when the connection closed.
     */
    async next(timeoutMs?: number): Promise<BusEvent> {
        const reply = await this.queue.take(timeoutMs);
        if (reply === 'timeout') throw new BrokTimeoutError('timed out waiting for a reply');
        if (reply === undefined) throw new ClosedError();
        if (reply instanceof RejectedError) throw reply;
        return reply;
    }

    /** Forgets the request: later replies arrive like any other event. */
    close(): void {
        this.forget();
        this.queue.end();
    }

    async *[Symbol.asyncIterator](): AsyncIterator<BusEvent> {
        try {
            for (;;) yield await this.next();
        } catch (error) {
            if (!(error instanceof ClosedError)) throw error;
        } finally {
            this.close();
        }
    }
}

/**
 * A session on the bus. Create it with `connectFromEnv` or `connect`.
 *
 * Keep taking events (`for await (const event of client)`) while the shard runs: a full inbox stops reading from the
 * bus, which also holds back replies.
 */
export class BrokClient implements AsyncIterable<BusEvent> {
    /** The authenticated name of this session. */
    identity = '';
    /** Workspace root, settings and llm routing. */
    context!: Context;
    /** Why the SDK closed the connection, when the bus sent something it cannot accept. */
    closeReason?: ProtocolError;

    private readonly reader = new FrameReader();
    private readonly inbox: Queue<BusEvent>;
    private readonly pending = new Map<string, Queue<Reply>>();
    /** A frame waiting for room in its queue; the socket is paused meanwhile. */
    private held?: { frame: ServerFrame; size: number };
    private welcomed?: { resolve: () => void; reject: (error: Error) => void };
    private inputEnded = false;
    private closed = false;
    private closing?: Promise<void>;
    private resumeScheduled = false;

    private constructor(
        private readonly socket: Socket,
        inboxCapacity: number,
    ) {
        this.inbox = new Queue(Math.max(inboxCapacity, 1), INBOX_BYTES, () => this.onSpace());
    }

    /** @internal */
    static open(options: ConnectOptions, handshakeMs: number): Promise<BrokClient> {
        const { endpoint, token, name, version } = options;
        const hello = encodeFrame({ type: 'hello', protocol: PROTOCOL_VERSION, name, version, token });
        const socket = createConnection(endpoint);
        const client = new BrokClient(socket, options.inboxCapacity ?? INBOX_EVENTS);
        return new Promise((resolve, reject) => {
            const timer = setTimeout(
                () => fail(new BrokTimeoutError('the bus did not answer the handshake in time')),
                handshakeMs,
            );
            const fail = (error: Error) => {
                clearTimeout(timer);
                client.welcomed = undefined;
                client.closed = true;
                socket.destroy();
                reject(error);
            };
            client.welcomed = {
                resolve: () => {
                    clearTimeout(timer);
                    client.welcomed = undefined;
                    resolve(client);
                },
                reject: fail,
            };
            socket.once('connect', () => socket.write(hello));
            socket.on('data', (chunk: Buffer) => {
                client.reader.push(chunk);
                client.pump();
            });
            socket.on('end', () => client.endInput());
            socket.on('close', () => {
                client.closed = true;
                client.endInput();
            });
            // A closed connection is a normal end; failing to connect is not.
            socket.on('error', (error: Error) => client.welcomed?.reject(error));
        });
    }

    private endInput(): void {
        this.inputEnded = true;
        this.pump();
    }

    /** Routes the buffered frames until one has to wait. */
    private pump(): void {
        try {
            while (!this.held) {
                const body = this.reader.next();
                if (!body) {
                    if (this.inputEnded) this.finish();
                    return;
                }
                const frame = decodeFrame(body);
                if (this.welcomed) this.handshake(frame);
                else if (!this.route(frame, body.length)) {
                    this.held = { frame, size: body.length };
                    this.socket.pause();
                }
            }
        } catch (error) {
            if (!(error instanceof ProtocolError)) throw error;
            if (this.welcomed) return this.welcomed.reject(error);
            this.closeReason = error;
            console.warn(`brok-sdk: bus connection failed: ${error.message}`);
            this.closed = true;
            this.socket.destroy();
            this.finish();
        }
    }

    private handshake(frame: ServerFrame): void {
        if (frame.type === 'welcome') {
            this.identity = frame.identity;
            this.context = frame.context;
            this.welcomed!.resolve();
        } else if (frame.type === 'error') {
            this.welcomed!.reject(new RejectedError(frame.code, frame.message));
        } else {
            this.welcomed!.reject(new HandshakeError('the bus did not send a welcome'));
        }
    }

    /** False when the queue of the frame is full. */
    private route(frame: ServerFrame, size: number): boolean {
        if (frame.type === 'event') {
            const { event } = frame;
            const waiting = event.correlationId && this.pending.get(event.correlationId);
            if (waiting) return waiting.offer(event);
            if (!this.inbox.offer(event, size)) return false;
            // The last event; replies to requests still arrive.
            if (event.topic === 'system:shutdown') this.inbox.end();
        } else if (frame.type === 'error') {
            const waiting = frame.correlationId && this.pending.get(frame.correlationId);
            if (waiting) return waiting.offer(new RejectedError(frame.code, frame.message));
            console.warn(`brok-sdk: bus reported an error (${frame.code}): ${frame.message}`);
        } else {
            console.warn('brok-sdk: ignoring an unexpected welcome frame');
        }
        return true;
    }

    private onSpace(): void {
        if (!this.held || this.resumeScheduled) return;
        this.resumeScheduled = true;
        queueMicrotask(() => {
            this.resumeScheduled = false;
            const held = this.held;
            if (!held || !this.route(held.frame, held.size)) return;
            this.held = undefined;
            this.socket.resume();
            this.pump();
        });
    }

    private finish(): void {
        if (this.welcomed) return this.welcomed.reject(new ClosedError());
        this.held = undefined;
        this.inbox.end();
        for (const queue of this.pending.values()) queue.end();
    }

    private async send(frame: object): Promise<void> {
        const data = encodeFrame(frame);
        if (this.closed || !this.socket.writable) throw new ClosedError();
        await new Promise<void>((resolve, reject) => {
            this.socket.write(data, (error) => (error ? reject(new ClosedError()) : resolve()));
        });
    }

    /** Adds subscriptions. Each must be covered by `subscribes_to` of shard.json. */
    async subscribe(...patterns: string[]): Promise<void> {
        await this.send({ type: 'subscribe', patterns: patterns.map(checkPattern) });
    }

    /** Publishes an event and returns its id. The topic must be allowed by `publishes_to`. */
    async publish(topic: string, payload?: unknown, options: { correlationId?: string } = {}): Promise<string> {
        const id = randomUUID();
        await this.publishAs(id, topic, payload, options.correlationId);
        return id;
    }

    /** Publishes a reply to `request` and returns its id. */
    reply(request: BusEvent, topic: string, payload?: unknown): Promise<string> {
        return this.publish(topic, payload, { correlationId: request.id });
    }

    private async publishAs(id: string, topic: string, payload: unknown, correlationId?: string): Promise<void> {
        const event = {
            id,
            topic: checkTopic(topic),
            timestamp_ms: Date.now(),
            payload: payload ?? null,
            correlation_id: correlationId,
        };
        await this.send({ type: 'publish', event });
    }

    /** Publishes a request and returns its replies, for requests answered by several events. */
    async openRequest(topic: string, payload?: unknown): Promise<Replies> {
        const id = randomUUID();
        const queue = new Queue<Reply>(REPLY_EVENTS, 0, () => this.onSpace());
        const replies = new Replies(id, queue, () => this.pending.delete(id));
        this.pending.set(id, queue);
        try {
            await this.publishAs(id, topic, payload);
        } catch (error) {
            replies.close();
            throw error;
        }
        return replies;
    }

    /**
     * Publishes a request and resolves with its first reply (the first on `replyTopic`, when given). Replies never
     * reach the inbox. See `Replies.next` for the errors.
     */
    async request(topic: string, payload: unknown, options: RequestOptions): Promise<BusEvent> {
        const replies = await this.openRequest(topic, payload);
        try {
            const deadline = performance.now() + options.timeoutMs;
            for (;;) {
                const reply = await replies.next(deadline - performance.now());
                if (options.replyTopic === undefined || reply.topic === options.replyTopic) return reply;
            }
        } finally {
            replies.close();
        }
    }

    /**
     * The next event of a subscription, or `undefined` when the shard should stop. `system:shutdown` is the last
     * event returned: exit within 3 seconds of it.
     */
    async receive(): Promise<BusEvent | undefined> {
        return (await this.inbox.take()) as BusEvent | undefined;
    }

    async *[Symbol.asyncIterator](): AsyncIterator<BusEvent> {
        for (let event = await this.receive(); event; event = await this.receive()) yield event;
    }

    /** Sends what was published and closes the connection. */
    close(): Promise<void> {
        this.closing ??= new Promise<void>((resolve) => {
            this.closed = true;
            this.finish();
            if (this.socket.destroyed) return resolve();
            // The bus may have stopped reading, and a pipe cannot be half closed.
            const timer = setTimeout(() => this.socket.destroy(), CLOSE_MS);
            this.socket.once('close', () => {
                clearTimeout(timer);
                resolve();
            });
            this.socket.end(() => this.socket.destroy());
        });
        return this.closing;
    }
}

/** Connects to the bus. */
export async function connect(options: ConnectOptions): Promise<BrokClient> {
    return BrokClient.open(options, HANDSHAKE_MS);
}

/** `connect` with the variables `brok run` sets (`BROK_ENDPOINT` and `BROK_TOKEN`). */
export async function connectFromEnv(
    name: string,
    version: string,
    options: { inboxCapacity?: number } = {},
): Promise<BrokClient> {
    const { BROK_ENDPOINT: endpoint, BROK_TOKEN: token } = process.env;
    if (endpoint === undefined) throw new MissingEnvError('BROK_ENDPOINT');
    if (token === undefined) throw new MissingEnvError('BROK_TOKEN');
    return connect({ ...options, endpoint, token, name, version });
}
