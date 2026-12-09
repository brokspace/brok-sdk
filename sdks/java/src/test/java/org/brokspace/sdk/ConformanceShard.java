package org.brokspace.sdk;

import java.time.Duration;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/** The shard the conformance suite tests (conformance/README.md), built on this SDK. */
public final class ConformanceShard {
    private ConformanceShard() {}

    public static void main(String[] args) {
        try (BrokClient client =
                BrokClient.connectFromEnv(System.getenv("BROK_SHARD_NAME"), BrokClient.SDK_VERSION)) {
            client.subscribe("conformance:*");
            for (Event event : client) {
                switch (event.topic()) {
                    case "conformance:context" -> {
                        Map<String, Object> context = new LinkedHashMap<>();
                        context.put("identity", client.identity());
                        context.put("workspace_root", client.context().workspaceRoot());
                        context.put("settings", client.context().settings());
                        client.reply(event, "conformance:context.result", context);
                    }
                    case "conformance:echo" -> client.reply(event, "conformance:echo.result", event.payload());
                    // On its own thread: events keep arriving while the reply is awaited.
                    case "conformance:search" -> {
                        Thread search = new Thread(() -> search(client, event));
                        search.setDaemon(true);
                        search.start();
                    }
                    default -> { }
                }
            }
        }
    }

    private static void search(BrokClient client, Event request) {
        Object query = ((Map<?, ?>) request.payload()).get("query");
        Event found = client.request("index:search", Map.of("query", query, "limit", 3), Duration.ofSeconds(20));
        List<Object> paths = new ArrayList<>();
        for (Object hit : (List<?>) ((Map<?, ?>) found.payload()).get("hits")) {
            paths.add(((Map<?, ?>) hit).get("path"));
        }
        client.reply(request, "conformance:search.result", Map.of("paths", paths));
    }
}
