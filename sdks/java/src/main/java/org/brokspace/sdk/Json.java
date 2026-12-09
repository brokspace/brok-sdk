package org.brokspace.sdk;

import java.math.BigDecimal;
import java.math.BigInteger;
import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.regex.Pattern;

/** A strict JSON reader and writer, so that the SDK has no dependency. */
final class Json {
    /** The nesting the bus accepts. It also stops a cycle while writing. */
    static final int MAX_DEPTH = 127;

    private static final Pattern NUMBER = Pattern.compile("-?(0|[1-9]\\d*)(\\.\\d+)?([eE][+-]?\\d+)?");

    private final String text;
    private int at;

    private Json(String text) {
        this.text = text;
    }

    /** Throws {@link IllegalArgumentException} when {@code text} is not one JSON value. */
    static Object read(String text) {
        Json json = new Json(text);
        Object value = json.value(0);
        json.skipSpace();
        if (json.at != text.length()) {
            throw invalid();
        }
        return value;
    }

    static String write(Object value) {
        StringBuilder out = new StringBuilder();
        write(value, out, 0);
        return out.toString();
    }

    private static IllegalArgumentException invalid() {
        return new IllegalArgumentException("invalid JSON");
    }

    private static void write(Object value, StringBuilder out, int depth) {
        // Every character is at least one byte: stop before a huge payload fills the memory.
        if (out.length() > Wire.MAX_FRAME_BYTES) {
            throw new BrokException.Payload("the payload is over the frame limit");
        }
        if (value == null || value instanceof Boolean) {
            out.append(value);
        } else if (value instanceof CharSequence string) {
            quote(string, out);
        } else if (value instanceof Number number) {
            number(number, out);
        } else if (value instanceof Map<?, ?> map) {
            nest(depth);
            out.append('{');
            String separator = "";
            for (Map.Entry<?, ?> entry : map.entrySet()) {
                if (!(entry.getKey() instanceof String key)) {
                    throw new BrokException.Payload("the keys of a JSON object must be strings");
                }
                out.append(separator);
                quote(key, out);
                out.append(':');
                write(entry.getValue(), out, depth + 1);
                separator = ",";
            }
            out.append('}');
        } else if (value instanceof Iterable<?> list) {
            nest(depth);
            out.append('[');
            String separator = "";
            for (Object item : list) {
                out.append(separator);
                write(item, out, depth + 1);
                separator = ",";
            }
            out.append(']');
        } else {
            throw new BrokException.Payload("not a JSON value: " + value.getClass().getName());
        }
    }

    private static void nest(int depth) {
        if (depth >= MAX_DEPTH) {
            throw new BrokException.Payload("the payload is nested too deeply");
        }
    }

    private static void number(Number number, StringBuilder out) {
        if (number instanceof Integer || number instanceof Long || number instanceof Short || number instanceof Byte
                || number instanceof BigInteger) {
            out.append(number);
        } else if (number instanceof BigDecimal) {
            out.append(number);
        } else {
            double d = number.doubleValue();
            if (!Double.isFinite(d)) {
                throw new BrokException.Payload("JSON has no NaN or infinity");
            }
            out.append(d);
        }
    }

    private static void quote(CharSequence string, StringBuilder out) {
        out.append('"');
        for (int i = 0; i < string.length(); i++) {
            char c = string.charAt(i);
            if (c == '"' || c == '\\') {
                out.append('\\').append(c);
            } else if (c < 0x20) {
                out.append(String.format("\\u%04x", (int) c));
            } else {
                out.append(c);
            }
        }
        out.append('"');
    }

    private void skipSpace() {
        while (at < text.length() && " \t\r\n".indexOf(text.charAt(at)) >= 0) {
            at++;
        }
    }

    private char peek() {
        if (at >= text.length()) {
            throw invalid();
        }
        return text.charAt(at);
    }

    /** Consumes {@code c} if it comes next. */
    private boolean next(char c) {
        skipSpace();
        if (peek() != c) {
            return false;
        }
        at++;
        return true;
    }

    private void expect(char c) {
        if (!next(c)) {
            throw invalid();
        }
    }

    private Object value(int depth) {
        skipSpace();
        char c = peek();
        if (c == '{' || c == '[') {
            if (depth >= MAX_DEPTH) {
                throw invalid();
            }
            at++;
            return c == '{' ? object(depth + 1) : array(depth + 1);
        }
        if (c == '"') {
            at++;
            return string();
        }
        for (String word : new String[] {"true", "false", "null"}) {
            if (text.startsWith(word, at)) {
                at += word.length();
                return word.equals("null") ? null : Boolean.valueOf(word);
            }
        }
        return number();
    }

    private Map<String, Object> object(int depth) {
        Map<String, Object> map = new LinkedHashMap<>();
        if (next('}')) {
            return map;
        }
        do {
            expect('"');
            String key = string();
            expect(':');
            map.put(key, value(depth));
        } while (next(','));
        expect('}');
        return map;
    }

    private List<Object> array(int depth) {
        List<Object> list = new ArrayList<>();
        if (next(']')) {
            return list;
        }
        do {
            list.add(value(depth));
        } while (next(','));
        expect(']');
        return list;
    }

    private Object number() {
        int start = at;
        while (at < text.length() && "+-.eE0123456789".indexOf(text.charAt(at)) >= 0) {
            at++;
        }
        // A bound on the digits: converting a huge integer takes quadratic time.
        if (at - start > 1000 || !NUMBER.matcher(text).region(start, at).matches()) {
            throw invalid();
        }
        String number = text.substring(start, at);
        if (number.indexOf('.') < 0 && number.indexOf('e') < 0 && number.indexOf('E') < 0) {
            // Integers stay integers, so they are written back the same way.
            BigInteger integer = new BigInteger(number);
            return integer.bitLength() < 64 ? (Object) integer.longValue() : integer;
        }
        double d = Double.parseDouble(number);
        if (!Double.isFinite(d)) {
            throw invalid();
        }
        return d;
    }

    /** The rest of a string whose opening quote was consumed. */
    private String string() {
        StringBuilder out = new StringBuilder();
        while (true) {
            char c = peek();
            at++;
            if (c == '"') {
                return out.toString();
            }
            if (c < 0x20) {
                throw invalid();
            }
            if (c != '\\') {
                out.append(c);
                continue;
            }
            char escape = peek();
            at++;
            switch (escape) {
                case '"', '\\', '/' -> out.append(escape);
                case 'n' -> out.append('\n');
                case 't' -> out.append('\t');
                case 'r' -> out.append('\r');
                case 'b' -> out.append('\b');
                case 'f' -> out.append('\f');
                case 'u' -> out.append(hex());
                default -> throw invalid();
            }
        }
    }

    private char hex() {
        if (at + 4 > text.length()) {
            throw invalid();
        }
        int value = 0;
        for (int end = at + 4; at < end; at++) {
            int digit = Character.digit(text.charAt(at), 16);
            if (digit < 0) {
                throw invalid();
            }
            value = value * 16 + digit;
        }
        return (char) value;
    }
}
