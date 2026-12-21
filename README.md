<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset=".github/assets/brokspace-on-dark.svg">
    <img src="https://raw.githubusercontent.com/brokspace/brok-sdk/staging/.github/assets/brokspace.svg" alt="Brokspace" height="44">
  </picture>
</p>
# brok-sdk

[![crates.io](https://img.shields.io/crates/v/brok-sdk.svg)](https://crates.io/crates/brok-sdk)
[![docs.rs](https://docs.rs/brok-sdk/badge.svg)](https://docs.rs/brok-sdk)

The contract between [Brokspace](https://github.com/brokspace/brok) and its
**shards**: the event protocol, the `shard.json` manifest and an async client
to join the local event bus.

```toml
[dependencies]
brok-sdk = "0.10"
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

## A shard in 20 lines

```rust
use brok_sdk::prelude::*;

#[tokio::main]
async fn main() -> Result<(), ClientError> {
    // `brok run` provides the endpoint and token through the environment.
    let (client, mut inbox) = BrokClient::connect_from_env("todo-finder", env!("CARGO_PKG_VERSION")).await?;
    client.subscribe([TopicPattern::new("file:changed")?]).await?;

    while let Some(event) = inbox.recv().await {
        if event.is::<Shutdown>() {
            break; // system events reach every shard
        }
        if let Ok(change) = event.decode::<FileChanged>() {
            eprintln!("{} files changed", change.changed.len());
        }
    }
    Ok(())
}
```

New to shards? [Write your first shard](https://github.com/brokspace/brok/blob/staging/docs/shard-tutorial.md)
walks through a complete one. Or start from the
[brok-shard-template](https://github.com/brokspace/brok-shard-template), a tested project with CI and release
automation (`brok shard new my-shard`).

## Other languages

The protocol is language-neutral: length-prefixed JSON frames over a Unix domain socket or a Windows named
pipe, with the endpoint and token in the environment. It is specified in [docs/protocol.md](https://github.com/brokspace/brok-sdk/blob/staging/docs/protocol.md),
including the Windows named pipe, and the [conformance suite](https://github.com/brokspace/brok-sdk/blob/staging/conformance/README.md) checks an implementation
in any language:

```sh
cargo run --example conformance -- <your program>
```

This crate is the Rust SDK. There are thin SDKs for [TypeScript](https://github.com/brokspace/brok-sdk/blob/staging/sdks/typescript/README.md),
[Python](https://github.com/brokspace/brok-sdk/blob/staging/sdks/python/README.md) and [Java](https://github.com/brokspace/brok-sdk/blob/staging/sdks/java/README.md) in [`sdks/`](https://github.com/brokspace/brok-sdk/blob/staging/sdks/README.md). The TypeScript SDK is
on npm (`npm install @brokspace/sdk`); Python and Java are not yet on PyPI and Maven Central, so install them from
the repository. To speak the protocol without them, see the reference shards in
[`conformance/clients`](https://github.com/brokspace/brok-sdk/tree/staging/conformance/clients) and the
[guide](https://github.com/brokspace/brok/blob/staging/docs/shards-other-languages.md).

## What is inside

| Module | Purpose |
|---|---|
| `client` | `BrokClient`: connect, subscribe, publish, `request`/`reply`, typed `call` |
| `payload` | Typed payloads for the well-known topics (`FileChanged`, `SearchRequest`, `AskRequest`, …) and the `Payload` trait for your own |
| `event` / `topic` | The event envelope and topic/pattern validation (`file:*`, `agent:ask.*`) |
| `manifest` | `ShardManifest` (entrypoint, `skills`, `contexts`, `agents`): parse, validate (all errors at once), capability report |
| `guard` | `Guard`: keep your own file access inside the declared paths ([not a security boundary](#guardrails)) |
| `frame` / `codec` | Wire format: length-prefixed JSON frames, 16 MiB cap |
| `transport` | Unix domain sockets / Windows named pipes behind one API |
| `env` | Environment variables set by `brok run` |
| `agent_execution` | The contract for agent-execution providers (`AgentProvider`, the policy envelope, normalized events, connectors), so a shard can run a coding agent for brok-agent |

## Request / reply

```rust
use std::time::Duration;
use brok_sdk::prelude::*;

async fn related_code(client: &BrokClient) -> Result<(), ClientError> {
    // Ask the index service (your manifest must allow publishing `index:search`).
    let request = SearchRequest::new("retry policy").limit(5);
    let results: SearchResults = client.call(&request, Duration::from_secs(10)).await?;
    for hit in results.hits {
        println!("{}:{} {}", hit.path, hit.start_line, hit.symbol.unwrap_or_default());
    }
    Ok(())
}
```

Replies are routed by the bus to the requester only.

## Guardrails

`Guard` helps a shard keep its own code inside what `shard.json` declares:

```rust,ignore
let guard = Guard::from_env()?; // fails unless `brok run` started the shard
let path = guard.read_path("src/main.rs")?; // refused outside `permissions.filesystem.read`
client.emit(&guard.refusals()).await?; // counts only; list `guard:refused` in `publishes_to`
```

**It is not a security boundary.** Permissions are consent, not protection, until the operating system enforces
them ([brokspace/brok#6](https://github.com/brokspace/brok/issues/6)). Code that does not ask the guard can open any
file you can, anyone can set the variables it reads, a link changed after a check is not seen, and the network and
programs are not covered.

## Your own events

```rust
use brok_sdk::Payload;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
pub struct TodoFound { pub path: String, pub line: u32, pub text: String }

impl Payload for TodoFound {
    const TOPIC: &'static str = "todo:found";
}
// client.emit(&TodoFound { … }).await?;
```

## Manifest schema

`shard.schema.json` describes `shard.json` for editors:

```json
{ "$schema": "https://raw.githubusercontent.com/brokspace/brok-sdk/main/shard.schema.json" }
```

The authoritative rules are in `ShardManifest::validate`; see the
[shard guide](https://github.com/brokspace/brok/blob/main/docs/shards.md).

## Compatibility

`PROTOCOL_VERSION` is exchanged in the handshake; the bus rejects clients
speaking another version. Additive changes keep the version; breaking changes
bump it together with the crate's major version.

## License

Licensed under the [MIT license](https://github.com/brokspace/brok-sdk/blob/staging/LICENSE). Releases up to v0.7.0 remain available under `MIT OR Apache-2.0`.
