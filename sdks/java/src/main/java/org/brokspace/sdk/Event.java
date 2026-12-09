package org.brokspace.sdk;

/**
 * A message on the bus.
 *
 * <p>The payload is JSON as Java objects: {@code Map<String, Object>}, {@code List<Object>}, {@code String},
 * {@code Long} (or {@code BigInteger}), {@code Double}, {@code Boolean} or {@code null}. It comes from another
 * program: check it before use.
 *
 * @param id unique id of the event
 * @param topic routing key, {@code namespace:name}
 * @param timestampMs milliseconds since the Unix epoch, set by the publisher
 * @param payload the JSON payload
 * @param correlationId id of the event this one answers, or {@code null}
 * @param source name of the publisher, set by the bus, so it can be trusted
 */
public record Event(String id, String topic, long timestampMs, Object payload, String correlationId, String source) {}
