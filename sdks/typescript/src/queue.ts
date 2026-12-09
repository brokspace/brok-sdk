// A queue bounded by count and bytes. When it is full the producer waits.

// Node reads a longer delay as 1 ms.
const MAX_TIMER_MS = 2 ** 31 - 1;

interface Waiter<T> {
    resolve: (item: T | undefined) => void;
    timer?: NodeJS.Timeout;
}

export class Queue<T> {
    private items: { item: T; size: number }[] = [];
    private waiters: Waiter<T>[] = [];
    private bytes = 0;
    ended = false;

    constructor(
        private readonly capacity: number,
        private readonly budget: number,
        private readonly onSpace: () => void,
    ) {}

    /** False when full: try again after `onSpace`. An ended queue takes and drops everything. */
    offer(item: T, size = 0): boolean {
        if (this.ended) return true;
        const share = Math.min(size, this.budget);
        const waiter = this.waiters.shift();
        if (waiter) {
            clearTimeout(waiter.timer);
            waiter.resolve(item);
            return true;
        }
        if (this.items.length >= this.capacity || this.bytes + share > this.budget) return false;
        this.items.push({ item, size: share });
        this.bytes += share;
        return true;
    }

    /** The next item; `undefined` once ended and empty, `'timeout'` after `timeoutMs`. */
    take(timeoutMs?: number): Promise<T | 'timeout' | undefined> {
        const next = this.items.shift();
        if (next) {
            this.bytes -= next.size;
            this.onSpace();
            return Promise.resolve(next.item);
        }
        if (this.ended) return Promise.resolve(undefined);
        return new Promise((resolve) => {
            const waiter: Waiter<T> = { resolve };
            if (timeoutMs !== undefined && Number.isFinite(timeoutMs)) {
                waiter.timer = setTimeout(() => {
                    this.waiters.splice(this.waiters.indexOf(waiter), 1);
                    resolve('timeout');
                }, Math.min(Math.max(timeoutMs, 0), MAX_TIMER_MS));
            }
            this.waiters.push(waiter);
        });
    }

    /** No more items; what is queued can still be taken. */
    end(): void {
        if (this.ended) return;
        this.ended = true;
        for (const waiter of this.waiters.splice(0)) {
            clearTimeout(waiter.timer);
            waiter.resolve(undefined);
        }
        this.onSpace();
    }
}
