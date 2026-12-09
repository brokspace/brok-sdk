package org.brokspace.sdk;

import java.time.Duration;
import java.util.Map;

/** Every reply to one request, in order. Close it when done (try with resources). */
public final class Replies implements AutoCloseable {
    private static final int CAPACITY = 64;

    private final String requestId;
    private final Map<String, BoundedQueue<Wire.Frame>> pending;
    final BoundedQueue<Wire.Frame> queue = new BoundedQueue<>(CAPACITY, 0);

    Replies(String requestId, Map<String, BoundedQueue<Wire.Frame>> pending) {
        this.requestId = requestId;
        this.pending = pending;
    }

    /**
     * The id of the request event.
     *
     * @return the id
     */
    public String requestId() {
        return requestId;
    }

    /**
     * The next reply.
     *
     * @param timeout how long to wait
     * @return the reply
     * @throws BrokException.Timeout after {@code timeout}
     * @throws BrokException.Rejected when the bus refused the request
     * @throws BrokException.Closed when the connection closed
     */
    public Event next(Duration timeout) {
        return next(Math.max(timeout.toNanos(), 0));
    }

    Event next(long nanos) {
        Wire.Frame frame;
        try {
            frame = queue.take(nanos);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
            throw new BrokException("interrupted while waiting for a reply", e);
        }
        if (frame instanceof Wire.Delivery delivery) {
            return delivery.event();
        }
        if (frame instanceof Wire.Failure failure) {
            throw new BrokException.Rejected(failure.code(), failure.message());
        }
        throw new BrokException.Closed();
    }

    /** Forgets the request: later replies arrive like any other event. */
    @Override
    public void close() {
        pending.remove(requestId);
        queue.end();
    }
}
