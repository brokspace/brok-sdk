# @brokspace/sdk

Write [Brokspace](https://github.com/brokspace/brok) shards in TypeScript or JavaScript. A thin client of the
local event bus, with no dependencies. Node 22.13 or newer, ES modules; Linux, macOS and Windows. Speaks **shard
protocol 1** ([specification](https://github.com/brokspace/brok-sdk/blob/main/docs/protocol.md)).

> **Not published yet.** Do not install a package of this name from a registry until this notice is gone. Build it
> from the repository: `cd sdks/typescript && npm ci && npm pack`, then `npm install <the .tgz>` in your shard.

```sh
npm install @brokspace/sdk
```

## Use

| | |
|---|---|
| Connect from the environment of `brok run` | `await connectFromEnv(name, version)` |
| Subscribe | `await client.subscribe('file:changed', 'my-shard:*')` |
| Take events | `for await (const event of client)` |
| Publish | `await client.publish(topic, payload)` |
| Reply | `await client.reply(event, topic, payload)` |
| Request, with a timeout | `await client.request(topic, payload, { timeoutMs: 10_000, replyTopic })` |
| Several replies to one request | `const replies = await client.openRequest(topic, payload)`, then `await replies.next(timeoutMs)` and `replies.close()` |
| Shut down | the loop ends; then `await client.close()` |

The loop over the events ends after `system:shutdown` (the last event it returns) and when the bus closes the
connection: close the client and let the process end, with exit code 0, within 3 seconds. Await every call: a
rejected promise nobody awaits ends a Node process.

Errors are subclasses of `BrokError`: `MissingEnvError`, `RejectedError` (with `code`), `HandshakeError`,
`ClosedError`, `BrokTimeoutError`, `ProtocolError`, `TopicError` and `PayloadError`. Connecting may also reject
with the error of Node.

Limits, as in the Rust SDK:

- A frame is at most 16 MiB. A larger publish rejects with `PayloadError`; a larger or malformed frame from the
  bus closes the connection and ends the loop, with the reason in `client.closeReason`.
- The handshake times out after 5 seconds.
- At most 256 events (32 MiB) wait for the shard. Then the SDK stops reading, which also holds back replies: keep
  taking events, and do not await slow work in the loop.
- Integers over `Number.MAX_SAFE_INTEGER` in a payload lose precision, as everywhere in JavaScript.
- Payloads come from other programs: check them, and resolve any path before using it.

## An example shard

It reports the `TODO` lines of changed files and answers a question by searching the index.

`shard.json`:

```json
{
  "$schema": "https://raw.githubusercontent.com/brokspace/brok-sdk/main/shard.schema.json",
  "name": "todo-sdk-typescript",
  "version": "0.1.0",
  "entrypoint": "bin/todo-sdk-typescript.cjs",
  "build": { "command": ["sh", "build.sh"], "artifact": "dist/todo-sdk-typescript.cjs" },
  "permissions": { "filesystem": { "read": ["."] }, "network": false, "process": ["node", "sh"] },
  "subscribes_to": ["file:changed", "todo-sdk-typescript:ask"],
  "publishes_to": ["todo-sdk-typescript:*", "index:search"]
}
```

`main.ts`:

```ts
import { readFile, realpath } from 'node:fs/promises';
import { resolve, sep } from 'node:path';
import { connectFromEnv } from '@brokspace/sdk';

const NAME = 'todo-sdk-typescript';

async function main(): Promise<void> {
    const client = await connectFromEnv(NAME, '0.1.0');
    const root = await realpath(client.context.workspaceRoot);
    await client.subscribe('file:changed', `${NAME}:ask`);

    for await (const event of client) {
        if (event.topic === 'file:changed') {
            for (const name of event.payload.changed ?? []) {
                // Paths come from events: stay inside the workspace. A missing file is skipped.
                const path = await realpath(resolve(root, name)).catch(() => '');
                if (!path.startsWith(root + sep)) continue;
                const text = await readFile(path, 'utf8').catch(() => '');
                for (const [index, line] of text.split('\n').entries()) {
                    if (line.includes('TODO')) await client.publish(`${NAME}:todo`, { path: name, line: index + 1 });
                }
            }
        } else if (event.topic === `${NAME}:ask`) {
            let answer: object;
            try {
                const query = { query: event.payload.query, limit: 5 };
                const found = await client.request('index:search', query, { timeoutMs: 10_000 });
                answer = { paths: found.payload.hits.map((hit: { path: string }) => hit.path) };
            } catch (error) {
                answer = { error: (error as Error).message };
            }
            await client.reply(event, `${NAME}:answer`, answer);
        }
    }
    await client.close();
}

main().catch((error) => {
    console.error(error.message);
    process.exitCode = 1;
});
```

brok installs **one file**, so `build.sh` bundles the shard and the SDK with [esbuild](https://esbuild.github.io/).
The `.cjs` name keeps the `package.json` of the user's workspace from changing how Node reads it:

```sh
#!/bin/sh
set -e
npm install --no-audit --no-fund @brokspace/sdk@0.1.0 esbuild
npx esbuild main.ts --bundle --platform=node --format=cjs \
    --banner:js='#!/usr/bin/env node' --outfile=dist/todo-sdk-typescript.cjs
```

Then, in a workspace:

```sh
brok shard install path/to/this/shard
brok restart
brok bus tail 'todo-sdk-typescript:*'
```

> **Windows:** the SDK works there. To install a shard like this one there without a native `.exe`, add
> `"runtime": ["node"]` to `shard.json` (brok newer than 0.25; Linux and macOS need nothing)
> ([details](https://github.com/brokspace/brok-sdk/blob/main/sdks/README.md#windows)).
