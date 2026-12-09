package org.brokspace.sdk;

import java.io.Closeable;
import java.io.IOException;
import java.net.UnixDomainSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.AsynchronousFileChannel;
import java.nio.channels.SocketChannel;
import java.nio.file.FileSystemException;
import java.nio.file.NoSuchFileException;
import java.nio.file.Path;
import java.nio.file.StandardOpenOption;
import java.util.concurrent.ExecutionException;
import java.util.concurrent.Future;

/** The byte stream to the bus. One thread may read while another writes. */
interface Transport extends Closeable {
    /** Bytes read, or -1 at the end of the stream. */
    int read(ByteBuffer into) throws IOException;

    int write(ByteBuffer from) throws IOException;

    static Transport open(String endpoint) throws IOException, InterruptedException {
        return System.getProperty("os.name").startsWith("Windows") ? pipe(endpoint) : socket(endpoint);
    }

    private static Transport socket(String path) throws IOException {
        SocketChannel channel = SocketChannel.open(UnixDomainSocketAddress.of(path));
        return new Transport() {
            @Override
            public int read(ByteBuffer into) throws IOException {
                return channel.read(into);
            }

            @Override
            public int write(ByteBuffer from) throws IOException {
                return channel.write(from);
            }

            @Override
            public void close() throws IOException {
                channel.close();
            }
        };
    }

    /**
     * A Windows named pipe. It is opened for overlapped I/O: with a plain file handle, a thread blocked in a read
     * would block a write from another thread.
     */
    private static Transport pipe(String name) throws IOException, InterruptedException {
        long deadline = System.nanoTime() + 5_000_000_000L;
        AsynchronousFileChannel channel;
        while (true) {
            try {
                channel = AsynchronousFileChannel.open(Path.of(name), StandardOpenOption.READ,
                        StandardOpenOption.WRITE);
                break;
            } catch (NoSuchFileException e) {
                throw e;
            } catch (FileSystemException busy) {
                // Every instance of the pipe is busy for a moment while the bus prepares the next one.
                if (System.nanoTime() > deadline) {
                    throw busy;
                }
                Thread.sleep(20);
            }
        }
        AsynchronousFileChannel pipe = channel;
        return new Transport() {
            @Override
            public int read(ByteBuffer into) throws IOException {
                return await(pipe.read(into, 0));
            }

            @Override
            public int write(ByteBuffer from) throws IOException {
                return await(pipe.write(from, 0));
            }

            @Override
            public void close() throws IOException {
                pipe.close();
            }

            private int await(Future<Integer> done) throws IOException {
                try {
                    return done.get();
                } catch (ExecutionException e) {
                    throw new IOException(e.getCause());
                } catch (InterruptedException e) {
                    Thread.currentThread().interrupt();
                    pipe.close();
                    throw new IOException(e);
                }
            }
        };
    }
}
