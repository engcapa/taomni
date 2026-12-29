package com.taomni.agent.hbase;

import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;

/** Pure contract checks. This class never initializes a listener, TLS or an HBase client. */
public final class FlagPolicyTest {
    private static FlagPolicy policy(String environment, String principal, String namespace, String row) {
        return new FlagPolicy("a".repeat(32), environment, principal, namespace, "rollout", row, "config", "active");
    }

    private static void require(boolean result) {
        if (!result) throw new AssertionError("Flag policy regression");
    }

    private static void rejected(Runnable action) {
        try {
            action.run();
            throw new AssertionError("Expected rejection");
        } catch (IllegalArgumentException expected) {
            // Only policy denials count.
        }
    }

    private static void grants() {
        List<Boolean> answers = new ArrayList<>(Collections.nCopies(25, false));
        require(!FlagPolicy.permits(answers));
        answers.set(20, true);
        require(FlagPolicy.permits(answers));
        answers.set(15, true);
        require(FlagPolicy.permits(answers));
        for (int i = 0; i < 25; ++i) {
            boolean prior = answers.get(i);
            answers.set(i, null);
            require(!FlagPolicy.permits(answers));
            answers.set(i, true);
            require(FlagPolicy.permits(answers) == prior);
            answers.set(i, prior);
        }
        require(!FlagPolicy.permits(answers.subList(0, 24)));
        answers.add(false);
        require(!FlagPolicy.permits(answers));
        require(!FlagPolicy.permits(null));
    }

    private static void cells() {
        for (String bad : List.of("", "a:b", "a/b", "a...", "A", "a*", "a\tb", "x".repeat(64))) {
            rejected(() -> policy("test", "worker_ro", "qa", bad));
        }
        rejected(() -> policy("production", "worker_ro", "qa", "builds"));
        rejected(() -> policy("test", "admin", "qa", "builds"));
        rejected(() -> policy("test", "worker_ro", "hbase", "builds"));
        require(FlagPolicy.flag("true".getBytes(StandardCharsets.US_ASCII)));
        require(!FlagPolicy.flag("false".getBytes(StandardCharsets.US_ASCII)));
        for (String bad : List.of("FALSE", "", "true\n", "0", "1", "true\0", "yes")) {
            rejected(() -> FlagPolicy.flag(bad.getBytes(StandardCharsets.US_ASCII)));
        }
    }

    private static void transport() {
        FlagPolicy policy = policy("test", "worker_ro", "qa", "builds");
        String expected = "f2d29a5bd0c0bdff1fff58d978a112183517fa277bbdd30a153cc9bcc1107b57";
        require(policy.digest().equals(expected));
        require(!policy("test", "worker_ro", "qa", "other").digest().equals(expected));
        String nonce = "e".repeat(32);
        String expectedReply = nonce + " " + expected + " 0\n";
        require(expectedReply.equals(new String(policy.response(nonce, false), StandardCharsets.US_ASCII)));
        require(policy.response(nonce, true).length == 100);
        rejected(() -> policy.response("0".repeat(32), true));
        rejected(() -> policy.response("a".repeat(33), true));
        String sample = "x".repeat(43);
        byte[] digest = FlagPolicy.sha256(sample.getBytes(StandardCharsets.US_ASCII));
        require(FlagPolicy.accepts(digest, "Bearer " + sample));
        for (String invalid : List.of("", sample, "Basic " + sample, "Bearer " + sample + "\n", "Bearer " + sample + "0")) {
            require(!FlagPolicy.accepts(digest, invalid));
        }
    }

    public static void main(String[] args) {
        cells();
        grants();
        transport();
        System.out.println("HBase flag policy, grants and framing passed");
    }
}
