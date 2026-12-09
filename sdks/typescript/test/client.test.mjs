// Limits, errors, timeouts and malformed input, against a scripted bus.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { mkdtempSync, readFileSync, rmSync } from 'node:fs';
import { createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, beforeEach, describe, it, mock } from 'node:test';

import * as sdk from '../dist/index.js';

const TOKEN = 'secret-token-for-tests';

const WELCOME = {
    type: 'welcome',
    protocol: 1,
    session_id: randomUUID(),
    identity: 'test',
    context: { workspace_root: '/work', settings: { a: 1 }, members: [{ id: 'api', root: '/api', has_brokspace: true }] },
};

function encode(frame) {
    const body = Buffer.from(JSON.stringify(frame));
    const head = Buffer.alloc(4);
    head.writeUInt32BE(body.length);
    return Buffer.concat([head, body]);
}

const event = (topic, payload = null, extra = {}) => ({
    type: 'event',
    event: { id: randomUUID(), topic, timestamp_ms: 1, payload, ...extra },
});

/** A Unix socket server, or a named pipe on Windows. */
class FakeBus {
    async start() {
        if (process.platform === 'win32') {
            this.endpoint = `\\\\.\\pipe\\brok-test-${randomUUID()}`;
        } else {
            this.folder = mkdtempSync(join(tmpdir(), 'brok-'));
            this.endpoint = join(this.folder, 'bus.sock');
        }
        this.buffer = Buffer.alloc(0);
        this.waiting = () => {};
        const connection = new Promise((resolve) => {
            this.server = createServer((socket) => {
                this.socket = socket;
                socket.on('data', (data) => {
                    this.buffer = Buffer.concat([this.buffer, data]);
                    this.waiting();
                });
                socket.on('error', () => {});
                resolve();
            });
        });
        this.connected = connection;
        await new Promise((resolve) => this.server.listen(this.endpoint, resolve));
    }

    async receive() {
        for (;;) {
            if (this.buffer.length >= 4 && this.buffer.length >= 4 + this.buffer.readUInt32BE(0)) {
                const end = 4 + this.buffer.readUInt32BE(0);
                const frame = JSON.parse(this.buffer.toString('utf8', 4, end));
                this.buffer = this.buffer.subarray(end);
                return frame;
            }
            await new Promise((resolve) => (this.waiting = resolve));
        }
    }

    async accept() {
        await this.connected;
        return this.receive();
    }

    send(...frames) {
        this.socket.write(Buffer.concat(frames.map(encode)));
    }

    /** Ends after sending. A pipe cannot be half closed: the handle has to go too. */
    hangUp(last = Buffer.alloc(0)) {
        this.socket.end(last, () => this.socket.destroy());
    }

    close() {
        this.socket?.destroy();
        this.server.close();
        if (this.folder) rmSync(this.folder, { recursive: true, force: true });
    }
}

it('states its version', () => {
    const manifest = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'));
    assert.equal(sdk.SDK_VERSION, manifest.version);
    assert.equal(sdk.PROTOCOL_VERSION, 1);
});

describe('client', { timeout: 60_000 }, () => {
    let bus;
    let client;
    let hello;

    beforeEach(async () => {
        bus = new FakeBus();
        await bus.start();
        mock.method(console, 'warn', () => {});
    });
    afterEach(async () => {
        await client?.close();
        client = undefined;
        bus.close();
        mock.restoreAll();
    });

    const connecting = (options = {}) =>
        sdk.connect({ endpoint: bus.endpoint, token: TOKEN, name: 'test', version: '1.0.0', ...options });

    async function joined(options) {
        const promise = connecting(options);
        hello = await bus.accept();
        bus.send(WELCOME);
        client = await promise;
        return client;
    }

    it('shakes hands', async () => {
        await joined();
        assert.deepEqual(hello, { type: 'hello', protocol: 1, name: 'test', version: '1.0.0', token: TOKEN });
        assert.equal(client.identity, 'test');
        assert.deepEqual(client.context.settings, { a: 1 });
        assert.deepEqual(client.context.members, [{ id: 'api', root: '/api', hasBrokspace: true }]);
    });

    for (const [what, answer, expected] of [
        ['a refusal', (b) => b.send({ type: 'error', code: 'unauthorized', message: 'bad token' }), sdk.RejectedError],
        ['another frame', (b) => b.send(event('a:b')), sdk.HandshakeError],
        ['a closed connection', (b) => b.hangUp(), sdk.ClosedError],
        ['garbage', (b) => b.socket.write(Buffer.from([0, 0, 0, 1, 0x7b])), sdk.ProtocolError],
    ]) {
        it(`fails the handshake on ${what}`, async () => {
            const promise = connecting();
            await bus.accept();
            answer(bus);
            await assert.rejects(promise, (error) => error instanceof expected && !error.message.includes(TOKEN));
        });
    }

    it('times out on a silent bus', async () => {
        await assert.rejects(connecting(), sdk.BrokTimeoutError);
    });

    it('fails when nothing listens', async () => {
        await assert.rejects(sdk.connect({ endpoint: `${bus.endpoint}-none`, token: TOKEN, name: 't', version: '1' }));
    });

    it('needs the environment of brok run', async () => {
        const saved = process.env.BROK_ENDPOINT;
        delete process.env.BROK_ENDPOINT;
        await assert.rejects(sdk.connectFromEnv('test', '1.0.0'), sdk.MissingEnvError);
        if (saved !== undefined) process.env.BROK_ENDPOINT = saved;
    });

    const body = (bytes) => {
        const head = Buffer.alloc(4);
        head.writeUInt32BE(bytes.length);
        return Buffer.concat([head, bytes]);
    };
    const oversized = Buffer.alloc(4);
    oversized.writeUInt32BE(sdk.MAX_FRAME_BYTES + 1);
    for (const [what, data] of [
        ['an oversized frame', oversized],
        ['invalid JSON', body(Buffer.from('{oops'))],
        ['invalid UTF-8', body(Buffer.from([0x22, 0xff, 0x22]))],
        ['NaN', body(Buffer.from('NaN'))],
        ['deeply nested JSON', body(Buffer.alloc(200_000, '['))],
        ['an unknown frame type', encode({ type: 'goodbye' })],
        ['an invalid topic', encode(event('Not A Topic'))],
        ['an event without id', encode({ type: 'event', event: { topic: 'a:b', timestamp_ms: 1 } })],
    ]) {
        it(`closes the connection on ${what}`, async () => {
            await joined();
            bus.socket.write(data);
            assert.equal(await client.receive(), undefined);
            assert.ok(client.closeReason instanceof sdk.ProtocolError);
            await assert.rejects(client.publish('a:b'), sdk.ClosedError);
        });
    }

    it('does not send invalid topics', async () => {
        await joined();
        for (const topic of ['', 'a', 'A:b', 'a:b\n', 'a:*', `a:${'b'.repeat(127)}`]) {
            await assert.rejects(client.publish(topic), sdk.TopicError, topic);
        }
        for (const pattern of ['*:a', 'a*', 'a:b*c']) {
            await assert.rejects(client.subscribe(pattern), sdk.TopicError, pattern);
        }
        await client.subscribe('*', 'a:*', 'a:b.*', 'a:b');
        assert.deepEqual((await bus.receive()).patterns, ['*', 'a:*', 'a:b.*', 'a:b']);
    });

    it('keeps the connection after an unwritable payload', async () => {
        await joined();
        const cycle = {};
        cycle.self = cycle;
        for (const payload of ['x'.repeat(sdk.MAX_FRAME_BYTES), 1n, cycle]) {
            await assert.rejects(client.publish('a:b', payload), sdk.PayloadError);
        }
        const id = await client.publish('a:b', { ok: true });
        assert.equal((await bus.receive()).event.id, id);
    });

    it('routes replies to the request', async () => {
        await joined();
        const promise = client.request('index:search', { query: 'q' }, { timeoutMs: 10_000, replyTopic: 'a:result' });
        const { event: request } = await bus.receive();
        bus.send(
            event('a:progress', 0, { correlation_id: request.id }),
            event('a:other', 1),
            event('a:result', 2, { correlation_id: request.id, source: 'brok' }),
        );
        const reply = await promise;
        assert.deepEqual([reply.payload, reply.source, reply.correlationId], [2, 'brok', request.id]);
        assert.equal((await client.receive()).payload, 1);
    });

    it('times out a request, and delivers its late reply as an event', async () => {
        await joined();
        const promise = client.request('a:ask', null, { timeoutMs: 20 });
        const rejected = assert.rejects(promise, sdk.BrokTimeoutError);
        const { event: request } = await bus.receive();
        await rejected;
        bus.send(event('a:late', null, { correlation_id: request.id }));
        assert.equal((await client.receive()).topic, 'a:late');
    });

    it('reports a rejected request', async () => {
        await joined();
        const rejected = assert.rejects(client.request('a:ask', null, { timeoutMs: 10_000 }), sdk.RejectedError);
        const { event: request } = await bus.receive();
        bus.send({ type: 'error', code: 'forbidden', message: 'no', correlation_id: request.id });
        await rejected;
    });

    it('delivers what arrived before the connection closed', async () => {
        await joined();
        const replies = await client.openRequest('a:ask');
        const { event: request } = await bus.receive();
        bus.send(event('a:one', null, { correlation_id: request.id }));
        bus.hangUp();
        assert.equal((await replies.next(10_000)).topic, 'a:one');
        await assert.rejects(replies.next(10_000), sdk.ClosedError);
        assert.equal(await client.receive(), undefined);
        assert.equal(client.closeReason, undefined);
    });

    it('carries on after an error frame', async () => {
        await joined();
        bus.send({ type: 'error', code: 'forbidden', message: 'no' }, WELCOME, event('a:b'));
        assert.equal((await client.receive()).topic, 'a:b');
    });

    it('ends the events with system:shutdown', async () => {
        await joined();
        bus.send(event('system:shutdown', { reason: 'test' }), event('a:after'));
        const topics = [];
        for await (const e of client) topics.push(e.topic);
        assert.deepEqual(topics, ['system:shutdown']);
        await client.publish('a:bye');
        assert.equal((await bus.receive()).event.topic, 'a:bye');
    });

    it('loses nothing when the inbox is full', async () => {
        await joined({ inboxCapacity: 4 });
        bus.send(...Array.from({ length: 2000 }, (_, n) => event('a:b', n)));
        await new Promise((resolve) => setTimeout(resolve, 50));
        for (let n = 0; n < 2000; n++) assert.equal((await client.receive()).payload, n);
    });

    it('delivers what was buffered before the bus closed', async () => {
        await joined({ inboxCapacity: 2 });
        bus.hangUp(Buffer.concat(Array.from({ length: 500 }, (_, n) => encode(event('a:b', n)))));
        await new Promise((resolve) => setTimeout(resolve, 50));
        let count = 0;
        for await (const _ of client) count++;
        assert.equal(count, 500);
    });
});
