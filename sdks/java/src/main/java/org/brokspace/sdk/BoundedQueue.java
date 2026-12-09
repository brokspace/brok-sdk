package org.brokspace.sdk;

import java.util.ArrayDeque;
import java.util.concurrent.TimeUnit;

/** A queue bounded by count and bytes. A full queue holds the producer back. */
final class BoundedQueue<T> {
    private record Item<T>(T value, int size) {}

    private final int capacity;
    private final long budget;
    private final ArrayDeque<Item<T>> items = new ArrayDeque<>();
    private long bytes;
    private boolean ended;

    BoundedQueue(int capacity, long budget) {
        this.capacity = Math.max(capacity, 1);
        this.budget = budget;
    }

    /** Waits for room. Drops the item once the queue ended. */
    synchronized void put(T value, int size) throws InterruptedException {
        int share = (int) Math.min(size, budget);
        while (!ended && (items.size() >= capacity || bytes + share > budget)) {
            wait();
        }
        if (!ended) {
            items.add(new Item<>(value, share));
            bytes += share;
            notifyAll();
        }
    }

    /**
     * The next item, or null once the queue ended and is empty. Waits {@code nanos} at most, for ever when
     * negative.
     */
    synchronized T take(long nanos) throws InterruptedException {
        long deadline = System.nanoTime() + nanos;
        while (items.isEmpty() && !ended) {
            if (nanos < 0) {
                wait();
                continue;
            }
            long left = deadline - System.nanoTime();
            if (left <= 0) {
                throw new BrokException.Timeout("timed out waiting for a reply");
            }
            TimeUnit.NANOSECONDS.timedWait(this, left);
        }
        Item<T> item = items.poll();
        if (item == null) {
            return null;
        }
        bytes -= item.size();
        notifyAll();
        return item.value();
    }

    /** No more items; what is queued can still be taken. */
    synchronized void end() {
        ended = true;
        notifyAll();
    }
}
