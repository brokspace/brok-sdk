package org.brokspace.sdk;

import java.util.List;

/**
 * What the runtime hands over when a shard connects.
 *
 * @param workspaceRoot absolute path of the workspace
 * @param settings {@code shards.<name>.settings} of {@code brok.yml}, as JSON objects, or {@code null}
 * @param llm the {@code llm} section of {@code brok.yml} without API keys, or {@code null}
 * @param members members of a Meta Workspace; empty when there are none
 */
public record ShardContext(String workspaceRoot, Object settings, Object llm, List<Member> members) {
    /**
     * A Meta Workspace member.
     *
     * @param id stable member id
     * @param root absolute folder of the member
     * @param hasBrokspace whether it has an index of its own
     */
    public record Member(String id, String root, boolean hasBrokspace) {}
}
