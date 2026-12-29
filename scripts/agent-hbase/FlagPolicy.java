package com.taomni.agent.hbase;

import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;
import java.util.Set;

/** Single fixed status cell. No request contributes a table, column or row. */
record FlagPolicy(
    String service, String environment, String principal, String namespace,
    String table, String row, String family, String qualifier
) {
    static final String PATH = "/taomni/hbase/v1/flag";
    static final String MEDIA = "application/vnd.taomni.hbase-flag.v1";
    static final String SCOPE = "taomni.hbase.flag.v1";

    FlagPolicy {
        if (!service.matches("[a-f0-9]{32}") || service.equals("0".repeat(32))
                || !Set.of("development", "test").contains(environment)
                || Set.of("root", "admin", "hbase", "administrator", "postgres").contains(principal)
                || principal.startsWith("pg_") || Set.of("default", "hbase", "system").contains(namespace)) {
            throw new IllegalArgumentException("Invalid service policy");
        }
        for (String name : List.of(principal, namespace, table, row, family, qualifier)) {
            if (!name.matches("[a-z][a-z0-9_]{0,62}")) {
                throw new IllegalArgumentException("Invalid status cell");
            }
        }
    }

    String digest() {
        String raw = String.join("\0", SCOPE, service, environment, principal,
                namespace, table, row, family, qualifier);
        return HexFormat.of().formatHex(sha256(raw.getBytes(StandardCharsets.US_ASCII)));
    }

    static byte[] sha256(byte[] value) {
        try {
            return MessageDigest.getInstance("SHA-256").digest(value);
        } catch (NoSuchAlgorithmException unavailable) {
            throw new IllegalStateException("SHA-256 unavailable");
        }
    }

    static boolean accepts(byte[] expected, String header) {
        if (expected.length != 32 || header == null || !header.matches("Bearer [a-zA-Z0-9_-]{43,128}")) {
            return false;
        }
        byte[] bytes = header.substring(7).getBytes(StandardCharsets.US_ASCII);
        try {
            return MessageDigest.isEqual(expected, sha256(bytes));
        } finally {
            Arrays.fill(bytes, (byte) 0);
        }
    }

    // In order: global, namespace, table, family, qualifier. At each
    // scope check READ, WRITE, EXEC, CREATE, ADMIN independently.
    static boolean permits(List<Boolean> results) {
        if (results == null || results.size() != 25) return false;
        for (int i = 0; i < results.size(); ++i) {
            Boolean answer = results.get(i);
            if (answer == null) return false;
            if (i != 15 && i != 20 && answer) return false;
        }
        return results.get(20);
    }

    static boolean flag(byte[] bytes) {
        if (Arrays.equals(bytes, new byte[]{'t','r','u','e'})) return true;
        if (Arrays.equals(bytes, new byte[]{'f','a','l','s','e'})) return false;
        throw new IllegalArgumentException("Invalid status value");
    }

    static boolean validNonce(String nonce) {
        return nonce != null && nonce.matches("[0-9a-f]{32}") && !nonce.equals("0".repeat(32));
    }

    byte[] response(String nonce, boolean enabled) {
        if (!validNonce(nonce)) throw new IllegalArgumentException("Invalid request");
        return (nonce + " " + digest() + (enabled ? " 1\n" : " 0\n")).getBytes(StandardCharsets.US_ASCII);
    }
}
