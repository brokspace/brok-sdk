// The shard the conformance suite tests (conformance/README.md), built on this SDK.
import { connectFromEnv, SDK_VERSION } from '../dist/index.js';

const client = await connectFromEnv(process.env.BROK_SHARD_NAME, SDK_VERSION);
await client.subscribe('conformance:*');

async function search(request) {
    const found = await client.request('index:search', { query: request.payload.query, limit: 3 }, { timeoutMs: 20_000 });
    await client.reply(request, 'conformance:search.result', { paths: found.payload.hits.map((hit) => hit.path) });
}

for await (const event of client) {
    if (event.topic === 'conformance:context') {
        await client.reply(event, 'conformance:context.result', {
            identity: client.identity,
            workspace_root: client.context.workspaceRoot,
            settings: client.context.settings,
        });
    } else if (event.topic === 'conformance:echo') {
        await client.reply(event, 'conformance:echo.result', event.payload);
    } else if (event.topic === 'conformance:search') {
        // Not awaited: events keep arriving while the reply is awaited.
        search(event).catch((error) => console.error(`search: ${error.message}`));
    }
}
await client.close();
