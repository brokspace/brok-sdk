# Shard SDKs for TypeScript, Python and Java

Thin clients of the local event bus of [brok](https://github.com/brokspace/brok), for shards written in other
languages than Rust (for Rust, use the [`brok-sdk` crate](../README.md)).

| Language | Package | Needs | Guide and example shard |
|---|---|---|---|
| TypeScript, JavaScript | `@brokspace/sdk` (npm) | Node 22.13 | [typescript](typescript/README.md) |
| Python | `brok-sdk`, imported as `brok_sdk` (PyPI) | Python 3.10 | [python](python/README.md) |
| Java | `org.brokspace:brok-sdk` (Maven Central) | Java 17 | [java](java/README.md) |

**Status of the registries (2026-12-10):**

| Language | State |
|---|---|
| TypeScript | **Published**: `npm install @brokspace/sdk` ([npm](https://www.npmjs.com/package/@brokspace/sdk), version 0.1.0) |
| Python | Not yet on PyPI. Install from this repository: see the [guide](python/README.md) |
| Java | Not yet on Maven Central. Install from this repository: see the [guide](java/README.md) |

Python and Java follow once their registries are set up. Publishing is described in [PUBLISHING.md](PUBLISHING.md).

## What they do

The same in the three languages: connect with the variables `brok run` sets, subscribe, publish, reply, request
with a timeout, and shut down. No typed payloads yet: payloads are plain JSON.

Each speaks **shard protocol 1** ([specification](../docs/protocol.md)), has no dependencies, and has its own
version, starting at 0.1.0. They follow the Rust SDK on limits and errors: 16 MiB frames, a 5 second handshake,
an inbox of 256 events or 32 MiB that holds the bus back when full, and a connection closed on a frame that cannot
be read. A publish over 16 MiB is an error of that call, and the connection stays open. One difference, because
of the languages: the events end after `system:shutdown`, so a shard that does not look for it still stops.

They pass the [conformance suite](../conformance/README.md) and their own tests on Linux, macOS and Windows in CI:

```sh
cargo build --examples
sdks/test.sh python        # or typescript, java
```

## Windows

The SDKs connect to the named pipe of the bus. Windows does not read a `#!` line, so a script cannot be started on its
own there, and brok appends `.exe` to an `entrypoint` without extension. Instead of building a native executable, name
the command that runs the script in `runtime` in `shard.json`:

| Language | `runtime` |
|---|---|
| Python | `["python3"]` |
| TypeScript | `["node"]` |
| Java | `["java", "-jar"]` |

brok then starts that command with the installed `entrypoint` as its argument, on every system, with no shell and no
`.exe`. It needs **a brok newer than 0.25** (older ones refuse the list, and so does `brok-sdk` 0.6 and older when it
reads the manifest) and the runtime on `PATH`; on Windows `python3` starts `python`. The example shards here keep their
`#!` line and no `runtime`, so they install on every brok, on Linux and macOS. The guide has the details, including
the `.cmd` shims of npm that brok does not find:
[Scripts and runtimes](https://github.com/brokspace/brok/blob/main/docs/shards.md#scripts-and-runtimes)
([brokspace/brok#500](https://github.com/brokspace/brok/issues/500)).
