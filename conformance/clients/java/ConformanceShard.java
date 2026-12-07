// The Java shard the conformance suite tests (conformance/README.md).
//
// Java 17 or newer, standard library only: a Unix socket on Linux and macOS, a
// named pipe opened as a file on Windows (docs/protocol.md).
import java.io.EOFException;
import java.io.IOException;
import java.io.RandomAccessFile;
import java.net.UnixDomainSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.ByteChannel;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashMap;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.UUID;

public class ConformanceShard {
    static final int MAX_FRAME_BYTES = 16 * 1024 * 1024;
    /** One thread: it reads, then writes. */
    static ByteChannel bus;

    public static void main(String[] args) throws Exception {
        bus = connect(System.getenv("BROK_ENDPOINT"));
        send(object("type", "hello", "protocol", 1, "name", System.getenv("BROK_SHARD_NAME"), "version", "0.1.0",
                "token", System.getenv("BROK_TOKEN")));
        Map<String, Object> welcome = receive();
        if (welcome == null || !"welcome".equals(welcome.get("type"))) {
            System.err.println("the bus refused the connection: " + (welcome == null ? null : welcome.get("message")));
            System.exit(1);
        }
        Map<String, Object> context = Json.object(welcome.get("context"));
        send(object("type", "subscribe", "patterns", List.of("conformance:*")));

        Map<Object, Object> searches = new HashMap<>(); // search event id to the request it answers
        for (Map<String, Object> frame = receive(); frame != null; frame = receive()) {
            if ("error".equals(frame.get("type"))) {
                System.err.println("bus error: " + frame.get("message"));
            }
            if (!"event".equals(frame.get("type"))) {
                continue;
            }
            Map<String, Object> event = Json.object(frame.get("event"));
            String topic = (String) event.get("topic");
            Object payload = event.get("payload");
            Object request = searches.remove(event.get("correlation_id"));
            if (topic.equals("system:shutdown")) {
                return;
            } else if (request != null) {
                List<Object> paths = new ArrayList<>();
                for (Object hit : (List<?>) Json.object(payload).get("hits")) {
                    paths.add(Json.object(hit).get("path"));
                }
                publish("conformance:search.result", object("paths", paths), request);
            } else if (topic.equals("conformance:context")) {
                publish("conformance:context.result", object("identity", welcome.get("identity"),
                        "workspace_root", context.get("workspace_root"), "settings", context.get("settings")),
                        event.get("id"));
            } else if (topic.equals("conformance:echo")) {
                publish("conformance:echo.result", payload, event.get("id"));
            } else if (topic.equals("conformance:search")) {
                Object query = Json.object(payload).get("query");
                searches.put(publish("index:search", object("query", query, "limit", 3), null), event.get("id"));
            }
        }
    }

    static ByteChannel connect(String endpoint) throws IOException, InterruptedException {
        if (!System.getProperty("os.name").startsWith("Windows")) {
            return SocketChannel.open(UnixDomainSocketAddress.of(endpoint));
        }
        long deadline = System.nanoTime() + 5_000_000_000L;
        while (true) {
            try {
                // Reads and writes of the file's channel go to the pipe in order.
                return new RandomAccessFile(endpoint, "rw").getChannel();
            } catch (IOException busy) {
                if (System.nanoTime() > deadline) {
                    throw busy;
                }
                Thread.sleep(20);
            }
        }
    }

    static String publish(String topic, Object payload, Object replyTo) throws IOException {
        String id = UUID.randomUUID().toString();
        Map<String, Object> event = object("id", id, "topic", topic, "timestamp_ms", System.currentTimeMillis(),
                "payload", payload);
        if (replyTo != null) {
            event.put("correlation_id", replyTo);
        }
        send(object("type", "publish", "event", event));
        return id;
    }

    /** An ordered map from alternating keys and values. */
    static Map<String, Object> object(Object... pairs) {
        Map<String, Object> map = new LinkedHashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            map.put((String) pairs[i], pairs[i + 1]);
        }
        return map;
    }

    /** Frames are JSON preceded by their length, four bytes big endian. */
    static void send(Map<String, Object> frame) throws IOException {
        byte[] data = Json.write(frame).getBytes(StandardCharsets.UTF_8);
        ByteBuffer out = ByteBuffer.allocate(4 + data.length).putInt(data.length).put(data).flip();
        while (out.hasRemaining()) {
            bus.write(out);
        }
    }

    /** The next frame, or null when the bus closed the connection. */
    static Map<String, Object> receive() throws IOException {
        ByteBuffer head = read(4);
        if (head == null) {
            return null;
        }
        int length = head.getInt();
        if (length < 0 || length > MAX_FRAME_BYTES) {
            throw new IOException("the bus announced a frame of " + Integer.toUnsignedString(length) + " bytes");
        }
        ByteBuffer body = read(length);
        return body == null ? null : Json.object(Json.read(StandardCharsets.UTF_8.decode(body).toString()));
    }

    static ByteBuffer read(int length) {
        ByteBuffer in = ByteBuffer.allocate(length);
        try {
            while (in.hasRemaining()) {
                if (bus.read(in) < 0) {
                    throw new EOFException();
                }
            }
        } catch (IOException closed) {
            return null; // the end of the stream, a broken pipe or a reset socket
        }
        return in.flip();
    }
}
