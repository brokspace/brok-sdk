package org.brokspace.sdk;

import static org.junit.jupiter.api.Assertions.assertEquals;
import static org.junit.jupiter.api.Assertions.assertThrows;

import java.math.BigInteger;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.Map;
import org.junit.jupiter.api.Test;

class JsonTest {
    @Test
    void roundTrips() {
        String text = "{\"s\":\"quote \\\" slash / é 中 \\u0001\\u000a\",\"n\":[0,-1,1.5,9007199254740991,"
                + "18446744073709551615],\"b\":[true,false,null],\"e\":[{},[],\"\"]}";
        assertEquals(text, Json.write(Json.read(text)));
        assertEquals(new BigInteger("18446744073709551615"), Json.read("18446744073709551615"));
        assertEquals(Long.MIN_VALUE, Json.read("-9223372036854775808"));
        assertEquals("𝄞/", Json.read("\"\\ud834\\udd1e\\/\""));
        assertEquals(1000.0, Json.read(" 1e3 "));
    }

    @Test
    void refusesWhatIsNotJson() {
        for (String text : List.of("", "{", "[1,]", "{\"a\":1,}", "{a:1}", "{\"a\" 1}", "[1 2]", "01", "1.", ".5",
                "+1", "NaN", "Infinity", "1e999", "tru", "nul", "\"abc", "\"\\x\"", "\"\\u12g4\"", "\"\u0001\"",
                "1 2", "'a'", "\ufeff1", "[".repeat(100_000), "1".repeat(2000))) {
            assertThrows(IllegalArgumentException.class, () -> Json.read(text), text);
        }
    }

    @Test
    void refusesWhatCannotBeWritten() {
        List<Object> cycle = new ArrayList<>();
        cycle.add(cycle);
        for (Object value : Arrays.asList(Double.NaN, Float.POSITIVE_INFINITY, new Object(), Map.of(1, 2), cycle)) {
            assertThrows(BrokException.Payload.class, () -> Json.write(value));
        }
        assertThrows(BrokException.Payload.class, () -> Wire.encode(Wire.object("s", "\ud800")));
        String large = "x".repeat(Wire.MAX_FRAME_BYTES);
        assertThrows(BrokException.Payload.class, () -> Wire.encode(Wire.object("s", large)));
    }
}
