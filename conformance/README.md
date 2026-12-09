# Conformance suite

Checks that a shard SDK, in any language, speaks the [shard protocol](../docs/protocol.md). The suite is a
scripted bus: it starts your program once per case with the variables `brok run` sets, and checks what arrives
on the wire. It runs on Linux, macOS and Windows, and needs no brok installation.

```sh
git clone https://github.com/brokspace/brok-sdk
cd brok-sdk
cargo run --example conformance -- python3 /path/to/your/conformance_shard.py
```

Everything after `--` is the program and its arguments, started from the current directory without a shell.
Build it first: the program should connect right away.

## The shard to write

A small program built on your SDK, which:

1. connects to `BROK_ENDPOINT`, sends `hello` with `BROK_TOKEN` and `BROK_SHARD_NAME`, and exits with an error
   if the answer is not a `welcome`;
2. subscribes to `conformance:*`;
3. answers each request below, with the request's `id` as `correlation_id`:

   | Event | Reply topic | Reply payload |
   |---|---|---|
   | `conformance:context` | `conformance:context.result` | `{"identity", "workspace_root", "settings"}` from the `welcome` |
   | `conformance:echo` | `conformance:echo.result` | the payload received, unchanged |
   | `conformance:search` `{"query"}` | `conformance:search.result` | `{"paths": [...]}`, the `path` of each hit of the search below |

   For `conformance:search`, publish `index:search` with `{"query": <the query>, "limit": 3}`, wait for the
   event whose `correlation_id` is its `id`, and keep answering other events meanwhile;
4. ignores events and fields it does not know, and carries on after an `error` frame;
5. exits with code 0 on `system:shutdown` and when the connection closes;
6. closes the connection and exits when a frame announces more than 16 MiB;
7. never prints the token.

## Reference shards

Each uses only the standard library (the Rust one uses this crate) and passes on all three systems in CI.
They are test programs that show the protocol itself; to write a shard, use the [SDK packages](../sdks/README.md),
which pass the same suite.

| Language | Code | Run |
|---|---|---|
| Rust | [`examples/conformance_shard.rs`](../examples/conformance_shard.rs) | `cargo build --examples`, then `... -- target/debug/examples/conformance_shard` |
| Python 3.8+ | [`clients/python`](clients/python) | `... -- python3 conformance/clients/python/conformance_shard.py` |
| TypeScript (Node 22.18+) | [`clients/typescript`](clients/typescript) | `... -- node conformance/clients/typescript/conformance-shard.mts` |
| Java 17+ | [`clients/java`](clients/java) | `javac -d out conformance/clients/java/*.java`, then `... -- java -cp out ConformanceShard` |
