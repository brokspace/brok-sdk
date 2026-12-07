// The TypeScript shard the conformance suite tests (conformance/README.md).
//
// Node's standard library only; Node 22.18 or newer runs the file as it is.
// `net` connects to a Unix socket path and to a Windows pipe name alike.
import { randomUUID } from 'node:crypto';
import { createConnection } from 'node:net';

const MAX_FRAME_BYTES = 16 * 1024 * 1024;

interface BusEvent {
    id: string;
    topic: string;
    timestamp_ms: number;
    payload?: any;
    correlation_id?: string;
}
type ServerFrame =
    | { type: 'welcome'; identity: string; context: { workspace_root: string; settings?: unknown } }
    | { type: 'event'; event: BusEvent }
    | { type: 'error'; message: string };

const socket = createConnection(process.env.BROK_ENDPOINT!);

/** Frames are JSON preceded by their length, four bytes big endian. */
function send(frame: object): void {
    const data = Buffer.from(JSON.stringify(frame));
    const head = Buffer.alloc(4);
    head.writeUInt32BE(data.length);
    socket.write(Buffer.concat([head, data]));
}

function publish(topic: string, payload: unknown, replyTo?: string): string {
    const event: BusEvent = { id: randomUUID(), topic, timestamp_ms: Date.now(), payload, correlation_id: replyTo };
    send({ type: 'publish', event });
    return event.id;
}

/** Ends the process once what was written is on its way. */
function exit(code: number): void {
    socket.end(() => process.exit(code));
}

let welcome: Extract<ServerFrame, { type: 'welcome' }> | undefined;
/** Search event id to the id of the request it answers. */
const searches = new Map<string, string>();

function handle(frame: ServerFrame): void {
    if (!welcome) {
        if (frame.type !== 'welcome') {
            console.error(`the bus refused the connection: ${frame.type === 'error' ? frame.message : frame.type}`);
            exit(1);
            return;
        }
        welcome = frame;
        send({ type: 'subscribe', patterns: ['conformance:*'] });
        return;
    }
    if (frame.type === 'error') console.error(`bus error: ${frame.message}`);
    if (frame.type !== 'event') return;
    const { id, topic, payload, correlation_id } = frame.event;
    const request = correlation_id && searches.get(correlation_id);
    if (topic === 'system:shutdown') {
        exit(0);
    } else if (request) {
        searches.delete(correlation_id!);
        publish('conformance:search.result', { paths: payload.hits.map((hit: { path: string }) => hit.path) }, request);
    } else if (topic === 'conformance:context') {
        const { workspace_root, settings } = welcome.context;
        publish('conformance:context.result', { identity: welcome.identity, workspace_root, settings }, id);
    } else if (topic === 'conformance:echo') {
        publish('conformance:echo.result', payload, id);
    } else if (topic === 'conformance:search') {
        searches.set(publish('index:search', { query: payload.query, limit: 3 }), id);
    }
}

// Chunks are joined only once a whole frame arrived, so large frames stay cheap.
let chunks: Buffer[] = [];
let buffered = 0;
let needed = 4;
socket.on('connect', () =>
    send({
        type: 'hello',
        protocol: 1,
        name: process.env.BROK_SHARD_NAME,
        version: '0.1.0',
        token: process.env.BROK_TOKEN,
    }),
);
socket.on('data', (data: Buffer) => {
    chunks.push(data);
    buffered += data.length;
    while (buffered >= needed) {
        const all = Buffer.concat(chunks);
        const length = all.readUInt32BE(0);
        if (length > MAX_FRAME_BYTES) {
            console.error(`the bus announced a frame of ${length} bytes`);
            socket.destroy();
            process.exitCode = 1;
            return;
        }
        needed = 4 + length;
        if (all.length < needed) {
            chunks = [all];
            return;
        }
        handle(JSON.parse(all.toString('utf8', 4, needed)));
        chunks = [all.subarray(needed)];
        buffered = all.length - needed;
        needed = 4;
    }
});
// A closed connection is a normal end; failing to connect is not.
socket.on('error', (error: Error) => {
    console.error(`bus connection: ${error.message}`);
    if (!welcome) process.exitCode = 1;
});
