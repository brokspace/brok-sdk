package org.brokspace.sdk;

import java.io.IOException;
import java.nio.ByteBuffer;
import java.time.Duration;
import java.util.Arrays;
import java.util.Iterator;
import java.util.List;
import java.util.Map;
import java.util.NoSuchElementException;
import java.util.UUID;
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.ConcurrentHashMap;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.TimeoutException;

/**
 * A session on the bus. Its methods may be called from several threads.
 *
 * <p>Keep taking events ({@code for (Event event : client)}) while the shard runs: a full inbox (256 events or
 * 32 MiB) stops reading from the bus, which also holds back replies. Handle slow work on its own thread.
 */
public final class BrokClient implements AutoCloseable, Iterable<Event> {
    /** Version of the wire protocol this SDK speaks. */
    public static final int PROTOCOL_VERSION = 1;

    /** Version of this library. */
    public static final String SDK_VERSION = "0.1.0";

    /** Largest frame, in bytes of JSON, in either direction. */
    public static final int MAX_FRAME_BYTES = Wire.MAX_FRAME_BYTES;

    private static final System.Logger LOG = System.getLogger("org.brokspace.sdk");
    private static final Duration HANDSHAKE = Duration.ofSeconds(5);
    private static final int INBOX_EVENTS = 256;
    private static final long INBOX_BYTES = 2L * Wire.MAX_FRAME_BYTES;

    private final Transport transport;
    private final Object writing = new Object();
    private final BoundedQueue<Event> inbox;
    private final Map<String, BoundedQueue<Wire.Frame>> pending = new ConcurrentHashMap<>();
    private final CompletableFuture<Wire.Frame> first = new CompletableFuture<>();
    private volatile boolean closed;
    private volatile BrokException.Protocol closeReason;
    private String identity;
    private ShardContext context;

    private BrokClient(Transport transport, int inboxCapacity) {
        this.transport = transport;
        this.inbox = new BoundedQueue<>(inboxCapacity, INBOX_BYTES);
    }

    /**
     * Connects with the variables {@code brok run} sets ({@code BROK_ENDPOINT} and {@code BROK_TOKEN}).
     *
     * @param name name of the shard, informational: the identity comes from the token
     * @param version version of the shard, informational
     * @return the connected client
     * @throws BrokException when a variable is missing or the connection fails
     */
    public static BrokClient connectFromEnv(String name, String version) {
        return connect(env("BROK_ENDPOINT"), env("BROK_TOKEN"), name, version);
    }

    private static String env(String variable) {
        String value = System.getenv(variable);
        if (value == null) {
            throw new BrokException.MissingEnv(variable);
        }
        return value;
    }

    /**
     * Connects to the bus at {@code endpoint}.
     *
     * @param endpoint a Unix socket path, or a pipe name on Windows
     * @param token the session token, a secret
     * @param name name of the shard, informational
     * @param version version of the shard, informational
     * @return the connected client
     * @throws BrokException when the connection fails or the bus refuses it
     */
    public static BrokClient connect(String endpoint, String token, String name, String version) {
        return connect(endpoint, token, name, version, INBOX_EVENTS);
    }

    /**
     * Connects with another inbox size.
     *
     * @param endpoint a Unix socket path, or a pipe name on Windows
     * @param token the session token, a secret
     * @param name name of the shard, informational
     * @param version version of the shard, informational
     * @param inboxCapacity events buffered before the SDK stops reading (default 256)
     * @return the connected client
     * @throws BrokException when the connection fails or the bus refuses it
     */
    public static BrokClient connect(
            String endpoint, String token, String name, String version, int inboxCapacity) {
        return connect(endpoint, token, name, version, inboxCapacity, HANDSHAKE);
    }

    static BrokClient connect(
            String endpoint, String token, String name, String version, int inboxCapacity, Duration handshake) {
        ByteBuffer hello = Wire.encode(Wire.object(
                "type", "hello", "protocol", PROTOCOL_VERSION, "name", name, "version", version, "token", token));
        Transport transport;
        try {
            transport = Transport.open(endpoint);
        } catch (IOException e) {
            throw new BrokException.Connect("cannot connect to the bus: " + e.getMessage(), e);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new BrokException.Connect("interrupted while connecting to the bus", e);
        }
        BrokClient client = new BrokClient(transport, inboxCapacity);
        try {
            client.shakeHands(hello, handshake);
        } catch (RuntimeException e) {
            client.close();
            throw e;
        }
        return client;
    }

    private void shakeHands(ByteBuffer hello, Duration timeout) {
        write(hello);
        Thread reader = new Thread(this::read, "brok-reader");
        reader.setDaemon(true);
        reader.start();
        Wire.Frame frame;
        try {
            frame = first.get(timeout.toNanos(), TimeUnit.NANOSECONDS);
        } catch (TimeoutException e) {
            throw new BrokException.Timeout("the bus did not answer the handshake in time");
        } catch (ExecutionException e) {
            throw (BrokException) e.getCause();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new BrokException("interrupted during the handshake", e);
        }
        if (frame instanceof Wire.Failure failure) {
            throw new BrokException.Rejected(failure.code(), failure.message());
        }
        if (!(frame instanceof Wire.Welcome welcome)) {
            throw new BrokException.Handshake("the bus did not send a welcome");
        }
        identity = welcome.identity();
        context = welcome.context();
    }

    /** The reader thread: the only one that reads. */
    private void read() {
        try {
            ByteBuffer head = ByteBuffer.allocate(4);
            while (fill(head.clear())) {
                int length = head.flip().getInt();
                if (length < 0 || length > Wire.MAX_FRAME_BYTES) {
                    throw new BrokException.Protocol(
                            "the bus announced a frame of " + Integer.toUnsignedString(length) + " bytes");
                }
                ByteBuffer body = ByteBuffer.allocate(length);
                if (!fill(body)) {
                    break;
                }
                Wire.Frame frame = Wire.decode(body.flip());
                if (first.isDone()) {
                    route(frame, length);
                } else {
                    first.complete(frame);
                }
            }
        } catch (BrokException.Protocol e) {
            if (!first.completeExceptionally(e)) {
                closeReason = e;
                LOG.log(System.Logger.Level.WARNING, "bus connection failed: " + e.getMessage());
            }
            disconnect();
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        } finally {
            closed = true;
            first.completeExceptionally(new BrokException.Closed());
            pending.values().forEach(BoundedQueue::end);
            inbox.end();
        }
    }

    /** False when the connection closed before the buffer was full. */
    private boolean fill(ByteBuffer into) {
        try {
            while (into.hasRemaining()) {
                if (transport.read(into) < 0) {
                    return false;
                }
            }
            return true;
        } catch (IOException closedConnection) {
            return false; // a broken pipe, a reset socket or our own close
        }
    }

    private void route(Wire.Frame frame, int size) throws InterruptedException {
        if (frame instanceof Wire.Delivery delivery) {
            Event event = delivery.event();
            BoundedQueue<Wire.Frame> waiting = waitingFor(event.correlationId());
            if (waiting != null) {
                waiting.put(frame, 0);
                return;
            }
            inbox.put(event, size);
            if (event.topic().equals("system:shutdown")) {
                inbox.end(); // the last event; replies still arrive
            }
        } else if (frame instanceof Wire.Failure failure) {
            BoundedQueue<Wire.Frame> waiting = waitingFor(failure.correlationId());
            if (waiting != null) {
                waiting.put(frame, 0);
            } else {
                LOG.log(System.Logger.Level.WARNING,
                        "bus reported an error (" + failure.code() + "): " + failure.message());
            }
        } else {
            LOG.log(System.Logger.Level.WARNING, "ignoring an unexpected welcome frame");
        }
    }

    private BoundedQueue<Wire.Frame> waitingFor(String correlationId) {
        return correlationId == null ? null : pending.get(correlationId);
    }

    private void write(ByteBuffer frame) {
        synchronized (writing) {
            if (closed) {
                throw new BrokException.Closed();
            }
            try {
                while (frame.hasRemaining()) {
                    transport.write(frame);
                }
            } catch (IOException e) {
                throw new BrokException.Closed();
            }
        }
    }

    /**
     * The authenticated name of this session.
     *
     * @return the identity
     */
    public String identity() {
        return identity;
    }

    /**
     * Workspace root, settings and llm routing.
     *
     * @return the context
     */
    public ShardContext context() {
        return context;
    }

    /**
     * Why the SDK closed the connection, when the bus sent something it cannot accept.
     *
     * @return the reason, or {@code null}
     */
    public BrokException.Protocol closeReason() {
        return closeReason;
    }

    /**
     * Adds subscriptions. Each must be covered by {@code subscribes_to} of shard.json.
     *
     * @param patterns topics or prefixes ending in {@code *}
     */
    public void subscribe(String... patterns) {
        List<String> checked = Arrays.stream(patterns).map(Wire::checkPattern).toList();
        write(Wire.encode(Wire.object("type", "subscribe", "patterns", checked)));
    }

    /**
     * Publishes an event. The topic must be allowed by {@code publishes_to}.
     *
     * @param topic the topic
     * @param payload JSON as Java objects, see {@link Event}
     * @return the id of the event
     */
    public String publish(String topic, Object payload) {
        String id = UUID.randomUUID().toString();
        publish(id, topic, payload, null);
        return id;
    }

    /**
     * Publishes a reply to {@code request}.
     *
     * @param request the event answered
     * @param topic the topic of the reply
     * @param payload JSON as Java objects
     * @return the id of the reply
     */
    public String reply(Event request, String topic, Object payload) {
        String id = UUID.randomUUID().toString();
        publish(id, topic, payload, request.id());
        return id;
    }

    private void publish(String id, String topic, Object payload, String correlationId) {
        Map<String, Object> event = Wire.object("id", id, "topic", Wire.checkTopic(topic),
                "timestamp_ms", System.currentTimeMillis(), "payload", payload);
        if (correlationId != null) {
            event.put("correlation_id", correlationId);
        }
        write(Wire.encode(Wire.object("type", "publish", "event", event)));
    }

    /**
     * Publishes a request and returns its replies, for requests answered by several events.
     *
     * @param topic the topic
     * @param payload JSON as Java objects
     * @return the replies; close it when done
     */
    public Replies openRequest(String topic, Object payload) {
        Replies replies = new Replies(UUID.randomUUID().toString(), pending);
        pending.put(replies.requestId(), replies.queue);
        try {
            publish(replies.requestId(), topic, payload, null);
        } catch (RuntimeException e) {
            replies.close();
            throw e;
        }
        if (closed) {
            replies.queue.end();
        }
        return replies;
    }

    /**
     * Publishes a request and returns its first reply. Replies never reach the inbox.
     *
     * @param topic the topic
     * @param payload JSON as Java objects
     * @param timeout how long to wait
     * @return the reply
     * @see Replies#next(Duration) for the errors
     */
    public Event request(String topic, Object payload, Duration timeout) {
        return request(topic, payload, timeout, null);
    }

    /**
     * Publishes a request and returns its first reply on {@code replyTopic}, skipping others such as progress
     * reports.
     *
     * @param topic the topic
     * @param payload JSON as Java objects
     * @param timeout how long to wait
     * @param replyTopic the topic of the reply wanted, or {@code null} for any
     * @return the reply
     * @see Replies#next(Duration) for the errors
     */
    public Event request(String topic, Object payload, Duration timeout, String replyTopic) {
        try (Replies replies = openRequest(topic, payload)) {
            long deadline = System.nanoTime() + timeout.toNanos();
            while (true) {
                Event reply = replies.next(Math.max(deadline - System.nanoTime(), 0));
                if (replyTopic == null || reply.topic().equals(replyTopic)) {
                    return reply;
                }
            }
        }
    }

    /**
     * Waits for the next event of a subscription. {@code system:shutdown} is the last one returned: exit within 3
     * seconds of it.
     *
     * @return the event, or {@code null} when the shard should stop
     */
    public Event receive() {
        try {
            return inbox.take(-1);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            return null;
        }
    }

    /** The events, as {@link #receive()} returns them. */
    @Override
    public Iterator<Event> iterator() {
        return new Iterator<>() {
            private Event next;
            private boolean done;

            @Override
            public boolean hasNext() {
                if (next == null && !done) {
                    next = receive();
                    done = next == null;
                }
                return next != null;
            }

            @Override
            public Event next() {
                if (!hasNext()) {
                    throw new NoSuchElementException();
                }
                Event event = next;
                next = null;
                return event;
            }
        };
    }

    /** Closes the connection. What was published is already sent. */
    @Override
    public void close() {
        closed = true;
        inbox.end();
        pending.values().forEach(BoundedQueue::end);
        disconnect();
    }

    private void disconnect() {
        closed = true;
        try {
            transport.close();
        } catch (IOException e) {
            LOG.log(System.Logger.Level.DEBUG, "closing the connection", e);
        }
    }
}
