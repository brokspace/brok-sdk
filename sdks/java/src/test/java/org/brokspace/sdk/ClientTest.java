package org.brokspace.sdk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertFalse;
import static org.junit.jupiter.api.Assertions.assertInstanceOf;
import static org.junit.jupiter.api.Assertions.assertNotNull;
import static org.junit.jupiter.api.Assertions.assertNull;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.io.IOException;
import java.net.StandardProtocolFamily;
import java.net.UnixDomainSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.ServerSocketChannel;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.time.Duration;
import java.util.ArrayList;
import java.util.List;
import java.util.Map;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.TimeUnit;
import org.junit.jupiter.api.AfterEach;
import org.junit.jupiter.api.BeforeEach;
import org.junit.jupiter.api.Test;
import org.junit.jupiter.api.Timeout;
import org.junit.jupiter.api.condition.DisabledOnOs;
import org.junit.jupiter.api.condition.OS;

/**
 * Limits, errors, timeouts and malformed input, against a scripted bus. Java cannot serve a named pipe, so on Windows
 * the conformance suite is what tests the connection.
 */
@DisabledOnOs(OS.WINDOWS)
@Timeout(60)
class ClientTest {
    private static final String TOKEN = "secret-token-for-tests";

    private Path folder;
    private String endpoint;
    private ServerSocketChannel server;
    private SocketChannel peer;
    private BrokClient client;
    private Map<?, ?> hello;

    @BeforeEach
    void listen() throws IOException {
        // The temporary folder of macOS is too long for a socket path.
        folder = Files.createTempDirectory(Path.of("/tmp"), "brok");
        endpoint = folder.resolve("bus.sock").toString();
        server = ServerSocketChannel.open(StandardProtocolFamily.UNIX);
        server.bind(UnixDomainSocketAddress.of(endpoint));
    }

    @AfterEach
    void close() throws IOException {
        if (client != null) {
            client.close();
        }
        if (peer != null) {
            peer.close();
        }
        server.close();
        Files.deleteIfExists(Path.of(endpoint));
        Files.delete(folder);
    }

    private static Map<String, Object> welcome() {
        return Wire.object("type", "welcome", "protocol", 1, "session_id", UUID.randomUUID().toString(),
                "identity", "test", "context", Wire.object("workspace_root", "/work", "settings", Map.of("a", 1),
                        "members", List.of(Wire.object("id", "api", "root", "/api", "has_brokspace", true))));
    }

    private static Map<String, Object> event(String topic, Object payload, String correlationId) {
        return Wire.object("type", "event", "event", Wire.object("id", UUID.randomUUID().toString(), "topic", topic,
                "timestamp_ms", 1, "payload", payload, "correlation_id", correlationId));
    }

    private static Map<String, Object> event(String topic, Object payload) {
        return event(topic, payload, null);
    }

    private CompletableFuture<BrokClient> connecting(int capacity, Duration handshake) throws IOException {
        CompletableFuture<BrokClient> connecting = new CompletableFuture<>();
        new Thread(() -> {
            try {
                connecting.complete(BrokClient.connect(endpoint, TOKEN, "test", "1.0.0", capacity, handshake));
            } catch (RuntimeException e) {
                connecting.completeExceptionally(e);
            }
        }).start();
        peer = server.accept();
        hello = received();
        return connecting;
    }

    private BrokClient joined(int capacity) throws Exception {
        CompletableFuture<BrokClient> connecting = connecting(capacity, Duration.ofSeconds(10));
        send(welcome());
        client = connecting.get(10, TimeUnit.SECONDS);
        return client;
    }

    private Map<?, ?> received() throws IOException {
        ByteBuffer head = read(4);
        ByteBuffer body = read(head.getInt());
        return (Map<?, ?>) Json.read(StandardCharsets.UTF_8.decode(body).toString());
    }

    private Map<?, ?> publishedEvent() throws IOException {
        return (Map<?, ?>) received().get("event");
    }

    private ByteBuffer read(int length) throws IOException {
        ByteBuffer in = ByteBuffer.allocate(length);
        while (in.hasRemaining()) {
            if (peer.read(in) < 0) {
                throw new IOException("closed");
            }
        }
        return in.flip();
    }

    private void write(ByteBuffer bytes) throws IOException {
        while (bytes.hasRemaining()) {
            peer.write(bytes);
        }
    }

    private void send(Map<String, Object> frame) throws IOException {
        write(Wire.encode(frame));
    }

    private static ByteBuffer body(byte[] bytes) {
        return ByteBuffer.allocate(4 + bytes.length).putInt(bytes.length).put(bytes).flip();
    }

    private static Throwable failure(CompletableFuture<?> future) {
        return assertThrows(Exception.class, () -> future.get(20, TimeUnit.SECONDS)).getCause();
    }

    @Test
    void shakesHands() throws Exception {
        joined(256);
        assertEquals(Wire.object("type", "hello", "protocol", 1L, "name", "test", "version", "1.0.0", "token", TOKEN),
                hello);
        assertEquals("test", client.identity());
        assertEquals(Map.of("a", 1L), client.context().settings());
        assertEquals(List.of(new ShardContext.Member("api", "/api", true)), client.context().members());
    }

    @Test
    void reportsARefusal() throws Exception {
        CompletableFuture<BrokClient> connecting = connecting(256, Duration.ofSeconds(10));
        send(Wire.object("type", "error", "code", "unauthorized", "message", "invalid session token"));
        BrokException.Rejected error = assertInstanceOf(BrokException.Rejected.class, failure(connecting));
        assertEquals("unauthorized", error.code());
        assertFalse(error.getMessage().contains(TOKEN));
    }

    @Test
    void reportsAnUnexpectedAnswer() throws Exception {
        CompletableFuture<BrokClient> connecting = connecting(256, Duration.ofSeconds(10));
        send(event("a:b", null));
        assertInstanceOf(BrokException.Handshake.class, failure(connecting));
    }

    @Test
    void reportsAClosedHandshake() throws Exception {
        CompletableFuture<BrokClient> connecting = connecting(256, Duration.ofSeconds(10));
        peer.close();
        assertInstanceOf(BrokException.Closed.class, failure(connecting));
    }

    @Test
    void timesOutOnASilentBus() throws Exception {
        CompletableFuture<BrokClient> connecting = connecting(256, Duration.ofMillis(200));
        assertInstanceOf(BrokException.Timeout.class, failure(connecting));
    }

    @Test
    void reportsThatNothingListens() {
        assertThrows(BrokException.Connect.class,
                () -> BrokClient.connect(endpoint + "-none", TOKEN, "test", "1.0.0"));
    }

    @Test
    void closesOnMalformedInput() throws Exception {
        ByteBuffer oversized = ByteBuffer.allocate(4).putInt(Wire.MAX_FRAME_BYTES + 1).flip();
        ByteBuffer negative = ByteBuffer.allocate(4).putInt(-1).flip();
        List<ByteBuffer> inputs = new ArrayList<>(List.of(oversized, negative));
        for (String text : List.of("{oops", "NaN", "[".repeat(200_000), "{\"type\":\"goodbye\"}")) {
            inputs.add(body(text.getBytes(StandardCharsets.UTF_8)));
        }
        inputs.add(body(new byte[] {'"', (byte) 0xff, '"'}));
        inputs.add(Wire.encode(event("Not A Topic", null)));
        inputs.add(Wire.encode(Wire.object("type", "event", "event", Wire.object("topic", "a:b", "timestamp_ms", 1))));
        for (ByteBuffer input : inputs) {
            joined(256);
            write(input);
            assertNull(client.receive());
            assertNotNull(client.closeReason());
            assertThrows(BrokException.Closed.class, () -> client.publish("a:b", null));
            client.close();
            peer.close();
        }
    }

    @Test
    void sendsNothingInvalid() throws Exception {
        joined(256);
        for (String topic : List.of("", "a", "A:b", "a:b\n", "a:*", "a:" + "b".repeat(127))) {
            assertThrows(BrokException.Topic.class, () -> client.publish(topic, null), topic);
        }
        for (String pattern : List.of("*:a", "a*", "a:b*c")) {
            assertThrows(BrokException.Topic.class, () -> client.subscribe(pattern), pattern);
        }
        assertThrows(BrokException.Payload.class, () -> client.publish("a:b", "x".repeat(Wire.MAX_FRAME_BYTES)));
        client.subscribe("*", "a:*", "a:b.*", "a:b");
        assertEquals(List.of("*", "a:*", "a:b.*", "a:b"), received().get("patterns"));
    }

    @Test
    void routesRepliesToTheRequest() throws Exception {
        joined(256);
        CompletableFuture<Event> reply = CompletableFuture.supplyAsync(
                () -> client.request("index:search", Map.of("query", "q"), Duration.ofSeconds(10), "a:result"));
        String id = (String) publishedEvent().get("id");
        send(event("a:progress", 0, id));
        send(event("a:other", 1));
        send(event("a:result", 2, id));
        assertEquals(2L, reply.get(10, TimeUnit.SECONDS).payload());
        assertEquals(1L, client.receive().payload());
    }

    @Test
    void timesOutARequestAndDeliversItsLateReply() throws Exception {
        joined(256);
        assertThrows(BrokException.Timeout.class, () -> client.request("a:ask", null, Duration.ofMillis(50)));
        String id = (String) publishedEvent().get("id");
        send(event("a:late", null, id));
        assertEquals("a:late", client.receive().topic());
    }

    @Test
    void reportsARejectedRequestAndAClosedConnection() throws Exception {
        joined(256);
        try (Replies replies = client.openRequest("a:ask", null)) {
            send(Wire.object("type", "error", "code", "forbidden", "message", "no",
                    "correlation_id", publishedEvent().get("id")));
            assertThrows(BrokException.Rejected.class, () -> replies.next(Duration.ofSeconds(10)));
        }
        try (Replies replies = client.openRequest("a:ask", null)) {
            send(event("a:one", null, (String) publishedEvent().get("id")));
            peer.close();
            assertEquals("a:one", replies.next(Duration.ofSeconds(10)).topic());
            assertThrows(BrokException.Closed.class, () -> replies.next(Duration.ofSeconds(10)));
        }
        assertNull(client.receive());
        assertNull(client.closeReason());
    }

    @Test
    void endsTheEventsWithShutdown() throws Exception {
        joined(256);
        send(Wire.object("type", "error", "code", "forbidden", "message", "no"));
        send(event("system:shutdown", Map.of("reason", "test")));
        send(event("a:after", null));
        List<String> topics = new ArrayList<>();
        client.forEach(event -> topics.add(event.topic()));
        assertEquals(List.of("system:shutdown"), topics);
        client.publish("a:bye", null);
        assertEquals("a:bye", publishedEvent().get("topic"));
    }

    @Test
    void losesNothingWhenTheInboxIsFull() throws Exception {
        joined(4);
        CompletableFuture<Void> sending = CompletableFuture.runAsync(() -> {
            try {
                for (int n = 0; n < 2000; n++) {
                    send(event("a:b", n));
                }
            } catch (IOException e) {
                throw new java.io.UncheckedIOException(e);
            }
        });
        for (long n = 0; n < 2000; n++) {
            assertEquals(n, client.receive().payload());
        }
        sending.get(10, TimeUnit.SECONDS);
    }
}
