# Shard SDKs for TypeScript, Python and Java

Thin clients of the local event bus of [brok](https://github.com/brokspace/brok), for shards written in other
languages than Rust (for Rust, use the [`brok-sdk` crate](../README.md)).

| Language | Package | Needs | Guide and example shard |
|---|---|---|---|
| TypeScript, JavaScript | `@brokspace/sdk` (npm) | Node 22.13 | [typescript](typescript/README.md) |
| Python | `brok-sdk`, imported as `brok_sdk` (PyPI) | Python 3.10 | [python](python/README.md) |
| Java | `org.brokspace:brok-sdk` (Maven Central) | Java 17 | [java](java/README.md) |

> **Not published yet.** None of these names is on its registry. Do not install them from a registry until this
> notice is gone; each guide says how to install from this repository. Publishing is described in
> [PUBLISHING.md](PUBLISHING.md).

## What they do

The same in the three languages: connect with the variables `brok run` sets, subscribe, publish, reply, request
with a timeout, and shut down. No typed payloads yet: payloads are plain JSON.

Each speaks **shard protocol 1** ([specification](../docs/protocol.md)), has no dependencies, and has its own
version, starting at 0.1.0. They follow the Rust SDK on limits and errors: 16 MiB frames, a 5 second handshake,
an inbox of 256 events or 32 MiB that holds the bus back when full, and a connection closed on a frame that cannot
be read. Two differences, because of the languages:

- the events end after `system:shutdown`, so a shard that does not look for it still stops;
- a publish over 16 MiB is an error of that call, and the connection stays open.

They pass the [conformance suite](../conformance/README.md) and their own tests on Linux, macOS and Windows in CI:

```sh
cargo build --examples
sdks/test.sh python        # or typescript, java
```

## Windows

The SDKs connect to the named pipe of the bus. **Installing is the limit:** a script entrypoint cannot be installed
as a shard on Windows. brok installs one file as the `entrypoint`, appends `.exe` to a name without extension, and
Windows does not read a `#!` line. So the example shards, like any Python, Node or Java script, run on Linux and
macOS; for Windows, build a native executable with your language's packaging tool and list it in `releases`.
Tracked in [brokspace/brok#500](https://github.com/brokspace/brok/issues/500).
