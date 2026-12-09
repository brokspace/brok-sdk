# brok-sdk for Python

Write [Brokspace](https://github.com/brokspace/brok) shards in Python. A thin asyncio client of the local event
bus, with no dependencies. Python 3.10 or newer; Linux, macOS and Windows. Speaks **shard protocol 1**
([specification](https://github.com/brokspace/brok-sdk/blob/main/docs/protocol.md)).

> **Not published yet.** Do not install a package of this name from a registry until this notice is gone. Install
> from the repository: `pip install "git+https://github.com/brokspace/brok-sdk#subdirectory=sdks/python"`.

```sh
pip install brok-sdk
```

## Use

| | |
|---|---|
| Connect from the environment of `brok run` | `brok_sdk.connect_from_env(name, version)` |
| Subscribe | `await client.subscribe("file:changed", "my-shard:*")` |
| Take events | `async for event in client:` |
| Publish | `await client.publish(topic, payload)` |
| Reply | `await client.reply(event, topic, payload)` |
| Request, with a timeout | `await client.request(topic, payload, timeout=10, reply_topic=None)` |
| Several replies to one request | `async with await client.open_request(topic, payload) as replies:` then `await replies.next(timeout)` |
| Shut down | the loop ends; leaving `async with` closes the connection |

The loop over the events ends after `system:shutdown` (the last event it returns) and when the bus closes the
connection: let the program end then, with exit code 0, within 3 seconds.

Errors are subclasses of `BrokError`: `MissingEnvError`, `RejectedError` (with `code`), `HandshakeError`,
`ClosedError`, `BrokTimeoutError`, `ProtocolError`, `TopicError` and `PayloadError`. Connecting may also raise
`OSError`.

Limits, as in the Rust SDK:

- A frame is at most 16 MiB. A larger publish raises `PayloadError`; a larger or malformed frame from the bus
  closes the connection and ends the loop, with the reason in `client.close_reason`.
- The handshake times out after 5 seconds.
- At most 256 events (32 MiB) wait for the shard. Then the SDK stops reading, which also holds back replies: keep
  taking events, and give slow work its own task.
- Payloads come from other programs: check them, and resolve any path before using it.

## An example shard

It reports the `TODO` lines of changed files and answers a question by searching the index.

`shard.json`:

```json
{
  "$schema": "https://raw.githubusercontent.com/brokspace/brok-sdk/main/shard.schema.json",
  "name": "todo-sdk-python",
  "version": "0.1.0",
  "entrypoint": "bin/todo-sdk-python",
  "build": { "command": ["sh", "build.sh"], "artifact": "dist/todo-sdk-python" },
  "permissions": { "filesystem": { "read": ["."] }, "network": false, "process": ["python3", "sh"] },
  "subscribes_to": ["file:changed", "todo-sdk-python:ask"],
  "publishes_to": ["todo-sdk-python:*", "index:search"]
}
```

`main.py`:

```python
import asyncio
import pathlib

import brok_sdk

NAME = "todo-sdk-python"


async def main():
    async with brok_sdk.connect_from_env(NAME, "0.1.0") as client:
        root = pathlib.Path(client.context.workspace_root).resolve()
        await client.subscribe("file:changed", f"{NAME}:ask")
        async for event in client:
            if event.topic == "file:changed":
                for name in event.payload.get("changed", []):
                    path = (root / name).resolve()
                    # Paths come from events: stay inside the workspace.
                    if path.is_relative_to(root) and path.is_file():
                        for number, line in enumerate(path.read_text(errors="replace").splitlines(), 1):
                            if "TODO" in line:
                                await client.publish(f"{NAME}:todo", {"path": name, "line": number})
            elif event.topic == f"{NAME}:ask":
                try:
                    query = {"query": event.payload["query"], "limit": 5}
                    found = await client.request("index:search", query, timeout=10)
                    answer = {"paths": [hit["path"] for hit in found.payload["hits"]]}
                except (KeyError, TypeError, brok_sdk.BrokError) as error:
                    answer = {"error": str(error)}
                await client.reply(event, f"{NAME}:answer", answer)


asyncio.run(main())
```

brok installs **one file**, so `build.sh` puts the shard and the SDK in a
[zipapp](https://docs.python.org/3/library/zipapp.html):

```sh
#!/bin/sh
set -e
rm -rf build dist
mkdir -p build dist
python3 -m pip install --quiet --target build brok-sdk==0.1.0
cp main.py build/__main__.py
python3 -m zipapp build --python "/usr/bin/env python3" --output dist/todo-sdk-python
```

Then, in a workspace:

```sh
brok shard install path/to/this/shard
brok restart
brok bus tail 'todo-sdk-python:*'
```

> **Windows:** the SDK works there. To install a shard like this one there without a native `.exe`, add
> `"runtime": ["python3"]` to `shard.json` (brok newer than 0.25; Linux and macOS need nothing)
> ([details](https://github.com/brokspace/brok-sdk/blob/main/sdks/README.md#windows)).
