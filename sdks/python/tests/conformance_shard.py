"""The shard the conformance suite tests (conformance/README.md), built on this SDK."""

import asyncio
import os

import brok_sdk


async def search(client, request):
    found = await client.request("index:search", {"query": request.payload["query"], "limit": 3}, timeout=20)
    await client.reply(request, "conformance:search.result", {"paths": [hit["path"] for hit in found.payload["hits"]]})


async def main():
    async with brok_sdk.connect_from_env(os.environ["BROK_SHARD_NAME"], brok_sdk.__version__) as client:
        await client.subscribe("conformance:*")
        searches = set()
        async for event in client:
            if event.topic == "conformance:context":
                await client.reply(event, "conformance:context.result", {
                    "identity": client.identity,
                    "workspace_root": client.context.workspace_root,
                    "settings": client.context.settings,
                })
            elif event.topic == "conformance:echo":
                await client.reply(event, "conformance:echo.result", event.payload)
            elif event.topic == "conformance:search":
                # In a task: events keep arriving while the reply is awaited.
                task = asyncio.create_task(search(client, event))
                searches.add(task)
                task.add_done_callback(searches.discard)


if __name__ == "__main__":
    asyncio.run(main())
