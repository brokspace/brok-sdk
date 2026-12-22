# Changelog

All notable changes to this crate are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the crate
adheres to [Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.10.2] - 2026-12-22

### Changed

- README: the logo and links use absolute GitHub URLs so they work on crates.io; the example depends on `brok-sdk = "0.10"` and the module table lists `agent_execution` and the `skills`, `contexts` and `agents` manifest fields (#81).

## [0.10.1] - 2026-12-20

### Fixed

- agent_execution: the plan-mode prompt says reading and searching the repositories is allowed; a real Codex plan run answered without reading them (brokspace/brok-agent#194).

## [0.10.0] - 2026-12-20

### Added

- `agent_execution`: the contract for agent-execution providers, moved from brok-agent so a shard can implement a provider ([brokspace/brok-agent#194](https://github.com/brokspace/brok-agent/issues/194), brok-agent ADR 0001). `AgentProvider` (`id`, `detect`, `run`), `Capabilities`, `Mode`, `ToolClass`, `Scope`, `Task`, `Cancel`, the policy envelope (`Level`, `Gate`, `Budget`, `Policy`, `Refusal`, `authorize`), the normalized `Event`s and the `Recorder` that builds a `TaskResult`, the `ToolConnector` slot, and the `brok-agent-events` JSON lines (`wire::parse_line`, `wire::to_line`). `Authorized` has private fields and only `authorize` builds it, so a provider in another crate can read the envelope but not forge one. Connector tools that change things reach an agent only in edit mode, each approved for the task as `connector/tool` in `Policy::approved_tools` (`ConnectorRegistry::hand_with`, checked again by `check_call`). Secret masking is injected (`Redactor`), so the SDK takes no redaction rules of its own. Additive: no new dependency, nothing in the wire protocol or the manifest changes.

## [0.9.0] - 2026-12-19

### Added

- `agents` in `shard.json`, the agent manifest kind: directories (relative to the shard) whose direct subfolders each hold an `AGENT.md` agent profile, a role an agent runtime can load ([brokspace/brok#83](https://github.com/brokspace/brok/issues/83)). Optional and additive: a shard now needs an `entrypoint`, `skills`, `contexts`, `agents`, or a combination; entries are checked like `contexts` (relative, no `..`, at most 10). `ShardManifest::agents`, the `capability_report` lines `agent profiles:` and `runs a process:  no (agents only)`, and `shard.schema.json` describe it. Manifests without `agents` are read and written exactly as before; readers built on 0.8 or older refuse a manifest with `agents`. The Hub does not accept agent packages from manifests yet.

## [0.8.0] - 2026-12-17

### Added

- `contexts` in `shard.json`: directories (relative to the shard) whose direct subfolders each hold a `POCKET.md` Pocket Context ([ADR 0045](https://github.com/brokspace/brok/blob/main/docs/adr/0045-pocket-context-format-and-scope.md)). Optional and additive: a shard now needs an `entrypoint`, `skills`, `contexts`, or a combination; each entry is checked like `skills` (relative, no `..`), at most 10 entries; topic permissions still need an `entrypoint`. `ShardManifest::contexts`, `capability_report` lines `pocket contexts:` and `runs a process:  no (contexts only)`, and `shard.schema.json` describe it. Manifests without `contexts` are read and written exactly as before (a compatibility test over the organization's shard manifests checks it); readers built on 0.7 or older refuse a manifest with `contexts` ([#68](https://github.com/brokspace/brok-sdk/issues/68)).

### Changed

- License: now MIT only (a single `LICENSE` file, `license = "MIT"` in the manifests); releases up to v0.7.0 remain available under MIT OR Apache-2.0 ([#61](https://github.com/brokspace/brok-sdk/issues/61)).
- The pull request template asks for `Closes #<issue-number>` and for an approved issue (`ready-for-agent`, `ready-for-human`, `help wanted` or `good first issue`) within [SCOPE.md](https://github.com/brokspace/brok/blob/main/SCOPE.md); see [Pull requests start with an issue](https://github.com/brokspace/.github/blob/main/CONTRIBUTING.md#pull-requests-start-with-an-issue).
- The TypeScript SDK `@brokspace/sdk` 0.1.0 is published on npm (verified: the package matches `sdks/typescript`). The docs ([README](README.md), [sdks/README.md](sdks/README.md), the TypeScript guide and [sdks/PUBLISHING.md](sdks/PUBLISHING.md)) now give the state per language: Python is not yet on PyPI and Java not yet on Maven Central, so those install from the repository ([#37](https://github.com/brokspace/brok-sdk/issues/37)).
- CI: the `Issue first` check (`issue / check`, not required) and its report. A pull request from a fork without a linked, approved issue fails the check, gets the `needs-issue` label and one comment; bots, release automation and maintainers are not checked ([brokspace/.github#41](https://github.com/brokspace/.github/issues/41)).
- Code owners: `.github/CODEOWNERS` now lists the `@brokspace/maintainers` team next to `@paulowdev`, with explicit rules for the sensitive paths. Advisory only: no ruleset requires code owner review ([brokspace/brok-sdk#65](https://github.com/brokspace/brok-sdk/issues/65)).

## [0.7.0] - 2026-12-10

### Added

- `runtime` in `shard.json` may be the command that runs the entrypoint, as a list (`["python3"]`, `["node"]`, `["java", "-jar"]`), besides `"native"`: a Python, TypeScript or Java shard installs and runs on Windows without a native `.exe`. brok starts the first entry, a bare program name looked up on `PATH`, with the other entries, the entrypoint and `args`, and no shell. Entries are checked by `ShardManifest::validate` and `check_runtime` (1 to 64 letters, digits and `.`, `_`, `+`, `-`, `=`, `,`: no path separator, space or shell character; at most 8) and need an `entrypoint`. `Runtime::command` returns the list, `entrypoint_path` appends no `.exe` to a file a runtime runs, `capability_report` has a `runs with:` line, and `shard.schema.json` describes it. A manifest with `"native"` or without `runtime` is read and written as before; readers built on 0.6 or older, and brok 0.25 or older, refuse a list ([brokspace/brok#500](https://github.com/brokspace/brok/issues/500)).
- Thin SDKs for shards in other languages, in [`sdks/`](sdks/README.md): `@brokspace/sdk` (TypeScript, Node 22.13+), `brok-sdk` (Python 3.10+, imported as `brok_sdk`) and `org.brokspace:brok-sdk` (Java 17+), each at 0.1.0, speaking shard protocol 1 over the Unix socket and the Windows named pipe, with no dependencies: connect from the environment, subscribe, publish, reply, request with a timeout and shut down. They pass the conformance suite on Linux, macOS and Windows in CI. **Not published to a registry yet**; the steps are in [sdks/PUBLISHING.md](sdks/PUBLISHING.md), and publishing is only started by hand ([#37](https://github.com/brokspace/brok-sdk/issues/37)).

### Changed

- `Runtime` is no longer `Copy` and has a second variant, `Command(Vec<String>)`: code that matches it exhaustively, or copies it, needs a change.
- The crate package no longer includes `sdks/`.

### Fixed

- Publishing a message over 16 MiB closed the whole connection: the writer task failed on the frame and stopped, so every later call returned `ClientError::Closed`. The call now fails by itself with the new `ClientError::FrameTooLarge { size, max }` (the size of the whole frame as JSON, and the limit), nothing is sent, and the connection stays usable. This covers `publish`, `emit`, `reply`, `request` and `call`, and matches the Python, TypeScript and Java SDKs. A frame of exactly 16 MiB is still sent. Code that matches `ClientError` exhaustively needs the new variant.

## [0.6.0] - 2026-12-08

### Added

- Context Packs over the bus: `PackRequest` (`index:pack`) and `PackReply` (`index:pack.result`) with `ContextPack`, the document of `brok pack --json`. `env::REQUESTS` (`BROK_REQUESTS`) lists the optional requests a runtime answers, so a shard does not wait for one an older brok ignores. Publishing `index:pack` needs it in `publishes_to` (brokspace/brok-agent#115).
- `AskDone.pack` and `PackUse`: whether a Context Pack was part of an answer's prompt, with how much it left out, or why there was none. Counts and a reason, never text. Optional and skipped when unset (brokspace/brok-agent#115).
- `SourceRef.start_line` and `end_line` of 0 mean a source without line numbers.
- A versioned specification of the shard protocol ([docs/protocol.md](docs/protocol.md), protocol 1), including the Windows named pipe for other languages.
- A conformance suite for shard SDKs in any language (`cargo run --example conformance -- <program>`), with reference shards in Rust, Python, TypeScript and Java that pass it on Linux, macOS and Windows in CI. They are test programs: no package is published ([#37](https://github.com/brokspace/brok-sdk/issues/37)).
- `Guard`: cooperative guardrails for a shard's own code. `from_env` fails when `brok run` did not start the shard, `read_path` and `write_path` refuse paths outside the declared ones (including `..` and links that lead out), and `refusals` counts what was refused, published as `GuardRefusals` on `guard:refused` (counts only, never paths). It is not a security boundary: permissions are consent, not protection, until brokspace/brok#6 ([#36](https://github.com/brokspace/brok-sdk/issues/36)).
- `ShardManifest.purpose` and `purpose` in `shard.schema.json`: why a shard exists, in a few sentences. Optional and left out when unset, so existing manifests parse and serialize as before. When present it must not be empty. Readers built on 0.5 or older (and brok 0.21 and older) refuse a manifest that has it, so authors who support them keep it out ([#42](https://github.com/brokspace/brok-sdk/issues/42), brokspace/brok#455).

Code that builds `ShardManifest` or `AskDone` with a struct literal needs the new fields (`purpose: None`; `pack: None` or `..Default::default()`), hence a minor (0.x) bump.

### Changed

- The README says the protocol is language-neutral and links to the guide for shards in other languages and to the planned SDKs ([#37](https://github.com/brokspace/brok-sdk/issues/37)).

## [0.5.0] - 2026-12-06

### Added

- `AskDone.usage` and `TokenUsage`: the input and output tokens the provider reported for an answer, summed over the calls of a workflow; counts only. Optional and skipped when unset, so 0.4 payloads parse and old shards and clients ignore it (brokspace/brok#71, brokspace/brok-agent#23).
- `AskDone` derives `Default`, so code that builds it can use `..Default::default()` and is not broken by later optional fields.

Code that builds `AskDone` with a struct literal needs the new field (`usage: None`) or `..Default::default()`, hence a minor (0.x) bump.

## [0.4.0] - 2026-12-02

### Added

- `FileChanged.member`: the Meta Workspace member the paths belong to (relative to that member). Unset for the workspace itself (brokspace/brok-agent#90).
- `AskRequest.workflow`: the workflow to answer with, for agents that orchestrate models (brokspace/brok#166).
- `AskDone.steps` and `RunStep`: the model calls a workflow made (role, provider, model, whether it answered), counts and names only (brokspace/brok-agent#54).

All three are optional and skipped when unused, so 0.3 payloads parse and old shards ignore them. Code that builds these structs with a literal needs the new fields (or `..Default::default()`), hence 0.4.

## [0.3.2] - 2026-11-28

### Added

- `RequestCancelled` (`system:request.cancelled`): the runtime tells whoever is working on a question that the client asking it has left, so it can stop, including a model request. Additive: older shards ignore it (brokspace/brok#219).

## [0.3.1] - 2026-11-26

### Changed

- The inbox holds at most 32 MiB of event frames, as well as at most `inbox_capacity` events; when full, the client stops reading until the shard takes events. Before, 256 large events could queue gigabytes (brokspace/brok-sdk#25).

## [0.3.0] - 2026-11-24

### Added

- `SearchRequest::scope` (`SearchScope::Repository`, the default and not sent, or `Workspace`) asks the index service to search the Meta Workspace members too; member hits carry the path `member:path`. An older index service ignores it.
- `SearchRequest::new`, `limit`, `focus` and `scope` builders.

### Changed

- Breaking: `SearchRequest` is `#[non_exhaustive]`, so it can grow without another breaking release. Build it with `SearchRequest::new(query)` instead of a struct literal. Released as 0.3.0.

## [0.2.0] - 2026-11-24

### Added

- `ShardContext::members` and `MemberInfo`: the Meta Workspace members (id, directory, whether they have a Brokspace of their own) that exist on this machine. Omitted from the frame when empty, and absent frames parse as empty.

### Changed

- Breaking for code that builds a `ShardContext` with a struct literal: it has a new field (use `..Default::default()`). Released as 0.2.0.

## [0.1.2] - 2026-10-30

### Fixed

- `ShardManifest::from_json` (and `load_from_dir`) ignore a leading byte
  order mark: a `shard.json` saved by Notepad or Windows PowerShell 5.1 was
  rejected as malformed and its shard ignored.

## [0.1.1] - 2026-10-25

### Added

- `AskRequest::history` (`ChatTurn`, `ChatRole`) for multi-turn chats.

First release published on crates.io.

## [0.1.0] - 2026-10-24

### Added

- Wire protocol v1: `Hello` / `Welcome` handshake, `Subscribe`, `Publish`,
  `Event` and `Error` frames as length-prefixed JSON (16 MiB cap).
- `Event` envelope with correlation ids, typed `Payload` trait and payloads
  for the well-known topics.
- Topic and topic pattern validation with coverage checks.
- `ShardManifest` (`shard.json`) parsing, exhaustive validation and
  capability reports, plus `shard.schema.json` for editors.
- Skill shards: `skills` directories in `shard.json` (`entrypoint` optional
  for skill-only shards) and `SkillInvocation` on `AskRequest`.
- Cross-platform transport (Unix domain sockets, Windows named pipes).
- `BrokClient` with pub/sub, request/reply streams and typed calls.
