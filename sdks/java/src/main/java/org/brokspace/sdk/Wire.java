package org.brokspace.sdk;

import java.nio.ByteBuffer;
import java.nio.CharBuffer;
import java.nio.charset.CharacterCodingException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.regex.Pattern;

/** The wire format of protocol 1 (docs/protocol.md): topics, frames and events. */
final class Wire {
    static final int MAX_FRAME_BYTES = 16 * 1024 * 1024;

    private static final Pattern TOPIC = Pattern.compile("[a-z0-9._-]+:[a-z0-9._-]+");
    private static final Pattern PREFIX = Pattern.compile("[a-z0-9._-]+:[a-z0-9._-]*\\*");
    private static final Pattern UUID = Pattern.compile(
            "[0-9a-fA-F]{8}(-?)[0-9a-fA-F]{4}\\1[0-9a-fA-F]{4}\\1[0-9a-fA-F]{4}\\1[0-9a-fA-F]{12}");
    private static final Set<String> ERROR_CODES =
            Set.of("unauthorized", "forbidden", "invalid_frame", "protocol_mismatch", "internal");

    private Wire() {}

    /** A frame the bus sends. */
    sealed interface Frame {}

    record Welcome(String identity, ShardContext context) implements Frame {}

    record Delivery(Event event) implements Frame {}

    record Failure(String code, String message, String correlationId) implements Frame {}

    private static boolean isTopic(Object value) {
        return value instanceof String topic && topic.length() <= 128 && TOPIC.matcher(topic).matches();
    }

    static String checkTopic(String topic) {
        if (!isTopic(topic)) {
            throw new BrokException.Topic("invalid topic \"" + topic
                    + "\": expected `namespace:name`, at most 128 characters of a-z 0-9 - _ .");
        }
        return topic;
    }

    static String checkPattern(String pattern) {
        if (pattern != null && (pattern.equals("*") || PREFIX.matcher(pattern).matches())) {
            return pattern;
        }
        return checkTopic(pattern);
    }

    /** An ordered object from alternating keys and values. */
    static Map<String, Object> object(Object... pairs) {
        Map<String, Object> map = new LinkedHashMap<>();
        for (int i = 0; i < pairs.length; i += 2) {
            map.put((String) pairs[i], pairs[i + 1]);
        }
        return map;
    }

    /** The frame with its length prefix. */
    static ByteBuffer encode(Map<String, Object> frame) {
        ByteBuffer body;
        try {
            // The encoder reports an unpaired surrogate instead of replacing it.
            body = StandardCharsets.UTF_8.newEncoder().encode(CharBuffer.wrap(Json.write(frame)));
        } catch (CharacterCodingException e) {
            throw new BrokException.Payload("the payload holds an unpaired surrogate");
        }
        int length = body.remaining();
        if (length > MAX_FRAME_BYTES) {
            throw new BrokException.Payload(
                    "a frame of " + length + " bytes is over the limit of " + MAX_FRAME_BYTES);
        }
        return ByteBuffer.allocate(4 + length).putInt(length).put(body).flip();
    }

    /** Reads the body of a frame. Unknown fields are ignored. */
    static Frame decode(ByteBuffer body) {
        Object value;
        try {
            value = Json.read(StandardCharsets.UTF_8.newDecoder().decode(body).toString());
        } catch (CharacterCodingException | IllegalArgumentException e) {
            throw new BrokException.Protocol("the bus sent a frame that is not valid JSON");
        }
        Map<?, ?> frame = asObject(value, "not an object");
        Object type = frame.get("type");
        if ("event".equals(type)) {
            return new Delivery(event(asObject(frame.get("event"), "`event` is not an object")));
        }
        if ("error".equals(type)) {
            String code = text(frame.get("code"), "unknown error code");
            require(ERROR_CODES.contains(code), "unknown error code");
            return new Failure(code, text(frame.get("message"), "an error without a message"),
                    optionalUuid(frame.get("correlation_id"), "`correlation_id`"));
        }
        if ("welcome".equals(type)) {
            require(frame.get("protocol") instanceof Long protocol && protocol >= 0, "invalid `protocol`");
            uuid(frame.get("session_id"), "`session_id`");
            return new Welcome(text(frame.get("identity"), "no `identity`"),
                    context(asObject(frame.get("context"), "`context` is not an object")));
        }
        throw invalid("unknown frame type");
    }

    // The frame itself is left out of the message: it may hold private data.
    private static BrokException.Protocol invalid(String what) {
        return new BrokException.Protocol("the bus sent an invalid frame: " + what);
    }

    private static void require(boolean condition, String what) {
        if (!condition) {
            throw invalid(what);
        }
    }

    private static Map<?, ?> asObject(Object value, String what) {
        if (value instanceof Map<?, ?> map) {
            return map;
        }
        throw invalid(what);
    }

    private static String text(Object value, String what) {
        if (value instanceof String string) {
            return string;
        }
        throw invalid(what);
    }

    private static String uuid(Object value, String what) {
        require(value instanceof String string && UUID.matcher(string).matches(), what + " is not a UUID");
        String d = ((String) value).replace("-", "").toLowerCase(java.util.Locale.ROOT);
        return d.substring(0, 8) + "-" + d.substring(8, 12) + "-" + d.substring(12, 16) + "-"
                + d.substring(16, 20) + "-" + d.substring(20);
    }

    private static String optionalUuid(Object value, String what) {
        return value == null ? null : uuid(value, what);
    }

    private static Event event(Map<?, ?> event) {
        Object topic = event.get("topic");
        require(isTopic(topic), "invalid topic");
        Object timestamp = event.get("timestamp_ms");
        require(timestamp instanceof Long millis && millis >= 0, "invalid `timestamp_ms`");
        Object source = event.containsKey("source") ? event.get("source") : "";
        return new Event(uuid(event.get("id"), "`id`"), (String) topic, (Long) timestamp, event.get("payload"),
                optionalUuid(event.get("correlation_id"), "`correlation_id`"),
                text(source, "`source` is not a string"));
    }

    private static ShardContext context(Map<?, ?> context) {
        Object raw = context.containsKey("members") ? context.get("members") : List.of();
        require(raw instanceof List<?>, "`members` is not a list");
        List<ShardContext.Member> members = new ArrayList<>();
        for (Object item : (List<?>) raw) {
            Map<?, ?> member = asObject(item, "invalid member");
            require(member.get("has_brokspace") instanceof Boolean, "invalid member");
            members.add(new ShardContext.Member(text(member.get("id"), "invalid member"),
                    text(member.get("root"), "invalid member"), (Boolean) member.get("has_brokspace")));
        }
        return new ShardContext(text(context.get("workspace_root"), "no `workspace_root`"), context.get("settings"),
                context.get("llm"), List.copyOf(members));
    }
}
