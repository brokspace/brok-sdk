package org.brokspace.sdk;

/** Errors of the SDK. Each kind is a nested subclass. */
public class BrokException extends RuntimeException {
    private static final long serialVersionUID = 1L;

    BrokException(String message) {
        super(message);
    }

    BrokException(String message, Throwable cause) {
        super(message, cause);
    }

    /** A variable {@code brok run} sets is missing. */
    public static final class MissingEnv extends BrokException {
        private static final long serialVersionUID = 1L;

        MissingEnv(String variable) {
            super("environment variable " + variable + " is not set; is this shard running under `brok run`?");
        }
    }

    /** No bus answers at the endpoint. */
    public static final class Connect extends BrokException {
        private static final long serialVersionUID = 1L;

        Connect(String message, Throwable cause) {
            super(message, cause);
        }
    }

    /** The bus answered the handshake with something unexpected. */
    public static final class Handshake extends BrokException {
        private static final long serialVersionUID = 1L;

        Handshake(String message) {
            super(message);
        }
    }

    /** The bus refused the connection or a published event. */
    public static final class Rejected extends BrokException {
        private static final long serialVersionUID = 1L;

        /** The code of the error frame. */
        private final String code;

        Rejected(String code, String message) {
            super("bus rejected request (" + code + "): " + message);
            this.code = code;
        }

        /**
         * Why, as the protocol names it, such as {@code forbidden}.
         *
         * @return the error code
         */
        public String code() {
            return code;
        }
    }

    /** The connection to the bus is closed. */
    public static final class Closed extends BrokException {
        private static final long serialVersionUID = 1L;

        Closed() {
            super("connection to the bus is closed");
        }
    }

    /** The bus or a reply did not arrive in time. */
    public static final class Timeout extends BrokException {
        private static final long serialVersionUID = 1L;

        Timeout(String message) {
            super(message);
        }
    }

    /** The bus sent a frame this SDK cannot accept; the connection is closed. */
    public static final class Protocol extends BrokException {
        private static final long serialVersionUID = 1L;

        Protocol(String message) {
            super(message);
        }
    }

    /** A topic or topic pattern is not valid. */
    public static final class Topic extends BrokException {
        private static final long serialVersionUID = 1L;

        Topic(String message) {
            super(message);
        }
    }

    /** An event cannot be written: not JSON, or larger than one frame. */
    public static final class Payload extends BrokException {
        private static final long serialVersionUID = 1L;

        Payload(String message) {
            super(message);
        }
    }
}
