# org.brokspace:brok-sdk

Write [Brokspace](https://github.com/brokspace/brok) shards in Java. A thin client of the local event bus, with no
dependencies. Java 17 or newer; Linux, macOS and Windows. Speaks **shard protocol 1**
([specification](https://github.com/brokspace/brok-sdk/blob/main/docs/protocol.md)).

> **Not published yet.** Do not resolve these coordinates from a registry until this notice is gone. Install it in
> your local Maven repository from a copy of the repository: `mvn -f sdks/java/pom.xml install`.

```xml
<dependency>
    <groupId>org.brokspace</groupId>
    <artifactId>brok-sdk</artifactId>
    <version>0.1.0</version>
</dependency>
```

## Use

| | |
|---|---|
| Connect from the environment of `brok run` | `BrokClient.connectFromEnv(name, version)` |
| Subscribe | `client.subscribe("file:changed", "my-shard:*")` |
| Take events | `for (Event event : client)` |
| Publish | `client.publish(topic, payload)` |
| Reply | `client.reply(event, topic, payload)` |
| Request, with a timeout | `client.request(topic, payload, Duration.ofSeconds(10))` (and a reply topic, optionally) |
| Several replies to one request | `try (Replies replies = client.openRequest(topic, payload))` then `replies.next(timeout)` |
| Shut down | the loop ends; leaving the `try` closes the connection |

Payloads are JSON as Java objects: `Map<String, Object>`, `List<Object>`, `String`, `Long` or another number,
`Boolean` and `null`. Use your JSON library to map them to your own classes.

The loop over the events ends after `system:shutdown` (the last event it returns) and when the bus closes the
connection: let `main` return then, with exit code 0, within 3 seconds.

Errors are unchecked subclasses of `BrokException`: `MissingEnv`, `Connect`, `Rejected` (with `code()`),
`Handshake`, `Closed`, `Timeout`, `Protocol`, `Topic` and `Payload`.

Limits, as in the Rust SDK:

- A frame is at most 16 MiB. A larger publish throws `Payload`; a larger or malformed frame from the bus closes
  the connection and ends the loop, with the reason in `client.closeReason()`.
- The handshake times out after 5 seconds.
- At most 256 events (32 MiB) wait for the shard. Then the SDK stops reading, which also holds back replies: keep
  taking events, and give slow work its own thread.
- Payloads come from other programs: check them, and resolve any path before using it.

## An example shard

It reports the `TODO` lines of changed files and answers a question by searching the index.

`shard.json`:

```json
{
  "$schema": "https://raw.githubusercontent.com/brokspace/brok-sdk/main/shard.schema.json",
  "name": "todo-sdk-java",
  "version": "0.1.0",
  "entrypoint": "bin/todo-sdk-java",
  "build": { "command": ["sh", "build.sh"], "artifact": "dist/todo-sdk-java" },
  "permissions": {
    "filesystem": { "read": ["."] },
    "network": false,
    "process": ["java", "sh"],
    "env": ["JAVA_HOME"]
  },
  "subscribes_to": ["file:changed", "todo-sdk-java:ask"],
  "publishes_to": ["todo-sdk-java:*", "index:search"]
}
```

`Main.java`:

```java
import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.List;
import java.util.Map;
import org.brokspace.sdk.BrokClient;
import org.brokspace.sdk.BrokException;
import org.brokspace.sdk.Event;

public class Main {
    static final String NAME = "todo-sdk-java";

    public static void main(String[] args) throws IOException {
        try (BrokClient client = BrokClient.connectFromEnv(NAME, "0.1.0")) {
            Path root = Path.of(client.context().workspaceRoot()).toRealPath();
            client.subscribe("file:changed", NAME + ":ask");
            for (Event event : client) {
                if (!(event.payload() instanceof Map<?, ?> payload)) {
                    continue;
                }
                if (event.topic().equals("file:changed") && payload.get("changed") instanceof List<?> changed) {
                    for (Object name : changed) {
                        report(client, root, String.valueOf(name));
                    }
                } else if (event.topic().equals(NAME + ":ask")) {
                    answer(client, event, String.valueOf(payload.get("query")));
                }
            }
        }
    }

    static void report(BrokClient client, Path root, String name) throws IOException {
        // Paths come from events: stay inside the workspace.
        Path path = root.resolve(name).normalize();
        if (!Files.isRegularFile(path) || !path.toRealPath().startsWith(root)) {
            return;
        }
        List<String> lines = new String(Files.readAllBytes(path), StandardCharsets.UTF_8).lines().toList();
        for (int i = 0; i < lines.size(); i++) {
            if (lines.get(i).contains("TODO")) {
                client.publish(NAME + ":todo", Map.of("path", name, "line", i + 1));
            }
        }
    }

    static void answer(BrokClient client, Event event, String query) {
        Object answer;
        try {
            Event found = client.request(
                    "index:search", Map.of("query", query, "limit", 5), Duration.ofSeconds(10));
            List<?> hits = (List<?>) ((Map<?, ?>) found.payload()).get("hits");
            answer = Map.of("paths", hits.stream().map(hit -> ((Map<?, ?>) hit).get("path")).toList());
        } catch (BrokException | ClassCastException | NullPointerException error) {
            answer = Map.of("error", String.valueOf(error.getMessage()));
        }
        client.reply(event, NAME + ":answer", answer);
    }
}
```

brok installs **one file**, so `build.sh` puts the shard and the SDK in one jar behind a shell line:

```sh
#!/bin/sh
set -e
rm -rf out dist lib
mkdir -p out dist lib
mvn -q -B dependency:copy -Dartifact=org.brokspace:brok-sdk:0.1.0 -DoutputDirectory=lib
javac --release 17 -cp lib/brok-sdk-0.1.0.jar -d out Main.java
(cd out && jar --extract --file ../lib/brok-sdk-0.1.0.jar org)
jar --create --file lib/shard.jar --main-class Main -C out .
{
    printf '#!/bin/sh\nexec java -Xmx128m -jar "$0" "$@"\n'
    cat lib/shard.jar
} > dist/todo-sdk-java
chmod +x dist/todo-sdk-java
```

Then, in a workspace:

```sh
brok shard install path/to/this/shard
brok restart
brok bus tail 'todo-sdk-java:*'
```

> **Windows:** the SDK works there. To install a shard like this one there without a native `.exe`, add
> `"runtime": ["java", "-jar"]` to `shard.json` (brok newer than 0.25; Linux and macOS need nothing)
> ([details](https://github.com/brokspace/brok-sdk/blob/main/sdks/README.md#windows)).
