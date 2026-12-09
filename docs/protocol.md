# Brokspace shard protocol

**Protocol version 1**, document revision 1.2.

How a shard talks to the local event bus of [brok](https://github.com/brokspace/brok), in any language. The
Rust crate `brok-sdk` implements it, and the [conformance suite](../conformance/README.md) checks other
implementations against it.

"Must" marks what an implementation needs to work; "should" marks what it needs to behave well.

## Versioning

- The **protocol version** is the integer sent in `hello` and `welcome` (`PROTOCOL_VERSION` in the crate). The
  bus refuses a client that speaks another one.
- Within version 1, additions are optional JSON fields, new topics and new payloads. A client **must** ignore
  fields and topics it does not know.
- The set of frame types and error codes is fixed for version 1. Adding one, or removing or changing the
  meaning of a field, needs a new protocol version.
- The **document revision** grows when this text changes: the second number for clarifications and additions,
  the first one together with the protocol version.

## Starting

`brok run` starts the shard's `entrypoint` in the workspace root with these variables, among others:

| Variable | Value |
|---|---|
| `BROK_ENDPOINT` | Address of the bus: a Unix socket path, or a pipe name on Windows |
| `BROK_TOKEN` | The session token of this shard. A secret: it must not be logged or stored |
| `BROK_SHARD_NAME` | The `name` of `shard.json` |
| `BROK_WORKSPACE` | Absolute workspace root |
| `BROK_FS_READ`, `BROK_FS_WRITE` | Declared paths, `;` separated |
| `BROK_NETWORK` | `1` or `0` |
| `BROK_REQUESTS` | Optional requests this runtime answers, `;` separated topics (`index:pack`). Absent: none |

The rest of the environment is scrubbed to OS basics and what `permissions.env` lists. Standard output and
error are captured line by line into the shard's log.

## Transport

A local, reliable, ordered byte stream in both directions.

### Linux and macOS

`BROK_ENDPOINT` is the path of a Unix domain stream socket. The bus creates it readable by its owner only.
The path may be anywhere (not necessarily under the workspace): use it as it is.

### Windows

`BROK_ENDPOINT` is a full named pipe name such as `\\.\pipe\brok-0123456789abcdef`. Use it as it is.

- Open it as a file for reading and writing (`CreateFile` with `GENERIC_READ | GENERIC_WRITE` and
  `OPEN_EXISTING`). The pipe is in byte mode, and remote clients are rejected.
- While the bus prepares the next instance, opening may fail with `ERROR_PIPE_BUSY` (231). Retry, for up to
  five seconds.
- A pipe cannot be half closed. Close the handle when you are done.
- The bus going away shows as a read of zero bytes or as a failure such as `ERROR_BROKEN_PIPE` (109). Treat
  both as a closed connection.
- A handle opened without overlapped I/O runs one operation at a time: **a thread blocked in a read blocks a
  write from another thread**. Either use one thread that reads, handles and then writes, or use overlapped I/O.

| Language | Linux and macOS | Windows |
|---|---|---|
| Python | `socket.socket(socket.AF_UNIX)` | `open(endpoint, "r+b", buffering=0)`; one thread |
| Node | `net.createConnection(endpoint)` | the same call (overlapped, so full duplex) |
| Java 17 | `SocketChannel.open(UnixDomainSocketAddress.of(endpoint))` | `new RandomAccessFile(endpoint, "rw").getChannel()` with one thread, or `AsynchronousFileChannel.open(Path.of(endpoint), READ, WRITE)` (overlapped) |

Working code for each is in [`conformance/clients`](../conformance/clients), and the [SDKs](../sdks/README.md) do this
for you.

The transport works on Windows in any of these languages. Installing is a separate matter: Windows does not read a
`#!` line, and brok appends `.exe` to an `entrypoint` without extension. To install a script there without building a
native executable, name the command that runs it in `runtime` in `shard.json` (`["python3"]`, `["node"]`,
`["java", "-jar"]`); brok then starts that command with the entrypoint as its argument, on every system, and appends no
`.exe`. That needs a brok newer than 0.25. See the
[shard guide](https://github.com/brokspace/brok/blob/main/docs/shards.md#scripts-and-runtimes).

## Framing

Every message in both directions is a **frame**: a 4 byte big endian unsigned length, then that many bytes of
UTF-8 JSON.

- A frame may arrive in pieces, and one read may hold several frames.
- A frame is at most 16 MiB (16,777,216 bytes of JSON). A reader must refuse a larger length before
  allocating it, and close the connection.
- A writer must not send a larger frame. A client whose publish would be larger fails that call with an error and
  sends nothing: the connection stays open and the next call works.

Each frame is a JSON object whose `type` names it. Clients send `hello`, `subscribe` and `publish`; the bus
sends `welcome`, `event` and `error`.

## Session

### 1. `hello`

The first frame, sent by the client within five seconds of connecting:

```json
{"type":"hello","protocol":1,"name":"my-shard","version":"0.1.0","token":"..."}
```

All fields are required. `token` is `BROK_TOKEN`. `name` and `version` are informational: the identity comes
from the token.

### 2. `welcome`

```json
{"type":"welcome","protocol":1,"session_id":"6f1c...","identity":"my-shard",
 "context":{"workspace_root":"/work/app","settings":{},"llm":{}}}
```

| Context field | Value |
|---|---|
| `workspace_root` | Absolute workspace root |
| `settings` | `shards.<name>.settings` of `brok.yml`; may be `null` or absent |
| `llm` | The `llm` section of `brok.yml`, without API keys; may be `null` or absent |
| `members` | Meta Workspace members, `[{"id","root","has_brokspace"}]`; absent when there are none |

If the bus refuses the session it sends an `error` instead and closes. The client must not send anything else
before the `welcome`, and should exit with an error when refused.

### 3. `subscribe`

```json
{"type":"subscribe","patterns":["file:changed","my-shard:*"]}
```

Each pattern must be covered by `subscribes_to` of the manifest. Allowed patterns take effect; the others are
reported together in one `error`. There is no acknowledgement, and no way to unsubscribe.

### 4. `publish`

```json
{"type":"publish","event":{"id":"<uuid>","topic":"my-shard:found","timestamp_ms":1764200000000,
 "payload":{"path":"a.py"}}}
```

The topic must be allowed by `publishes_to`, otherwise the bus answers with an `error` whose `correlation_id`
is the event's `id`. There is no acknowledgement of a publish.

### Events

The same object travels both ways:

| Field | Required | Value |
|---|---|---|
| `id` | yes | A new UUID, as a string, chosen by the publisher |
| `topic` | yes | A topic |
| `timestamp_ms` | yes | Integer milliseconds since the Unix epoch |
| `payload` | no | Any JSON; `null` when absent |
| `correlation_id` | no | `id` of the event this one answers |
| `source` | no | Set by the bus to the publisher's identity; what a client sends is overwritten |

Numbers that a payload defines as integers (such as `limit`) must be written without a decimal point.

The bus sends:

```json
{"type":"event","event":{...}}
{"type":"error","code":"forbidden","message":"...","correlation_id":"<uuid>"}
```

| `code` | Meaning | The connection |
|---|---|---|
| `unauthorized` | Missing or invalid token | is closed |
| `protocol_mismatch` | Another protocol version | is closed |
| `invalid_frame` | Malformed or unexpected frame | is closed, except for a second `hello` |
| `forbidden` | A topic outside the manifest | stays open |
| `internal` | The bus failed | may close |

`correlation_id` is present only when the error is about a published event.

## Topics and delivery

A topic is `namespace:name`, up to 128 characters; both parts use lowercase ASCII letters, digits, `-`, `_`
and `.`. A pattern is a topic, a prefix ending in `*` that includes the namespace (`file:*`, `agent:ask.*`),
or `*`.

- A client receives the events matching its subscriptions, but never its own.
- **Replies**: an event whose `correlation_id` is the `id` of an event you published reaches only you, without a
  subscription. The bus remembers requests for a limited time and number (15 minutes and 65,536 today); a
  later reply is routed like any other event. So match `correlation_id` against the requests you are waiting
  for, and ignore the others.
- To answer a request, publish with its `id` as your `correlation_id`, on a topic `publishes_to` allows.
- Other events keep arriving while you wait for a reply: keep handling them.
- A client that reads too slowly loses events.
- The `system:` namespace belongs to the runtime. Its events reach every client without a subscription.

| System topic | Payload | What to do |
|---|---|---|
| `system:shutdown` | `{"reason":"..."}` | Exit with code 0 within 3 seconds |
| `system:request.cancelled` | `{"request":"<event id>"}` | The client asking an `agent:ask` you received has left: stop working on it, model calls included |

The well-known topics and their payloads are typed in [`src/payload.rs`](../src/payload.rs).

### Optional requests

A request added after protocol 1 was first published is answered only by a newer runtime, which says so in
`BROK_REQUESTS`. Check it before you wait for a reply.

| Request | Reply | Payloads |
|---|---|---|
| `index:pack` | `index:pack.result` | `{"task","paths"?,"symbols"?,"max_tokens"?,"max_bytes"?}` and `{"pack"?,"error"?}`: a [Context Pack](https://github.com/brokspace/brok/blob/main/docs/memory.md#context-packs), the document of `brok pack --json` |

## Ending

Exit with code 0 on `system:shutdown` or when the connection closes, within 3 seconds. Any other exit code
counts as a crash, and brok restarts the shard.

## What the bus enforces

Topic permissions, the `source` of events and reply routing. File and network permissions in `shard.json` are
consent, not protection, until the operating system enforces them
([brokspace/brok#6](https://github.com/brokspace/brok/issues/6)). Payloads come from other programs: validate
them, and resolve any path before using it.
