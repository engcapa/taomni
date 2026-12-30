package com.taomni.agent.hbase;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.security.MessageDigest;
import java.security.NoSuchAlgorithmException;
import java.util.ArrayList;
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

    // The group service never accepts the family-wide READ supported
    // by the standalone cell endpoint.
    static boolean qualifierOnly(List<Boolean> results) {
        return permits(results) && !results.get(15);
    }

    record Sample(boolean value, long timestamp) {
        Sample {
            if (timestamp < 0 || timestamp == Long.MAX_VALUE) throw new IllegalArgumentException();
        }
    }
    interface Reader {
        Sample read(FlagPolicy fixed) throws IOException;
    }

    // Each second read must match both value and version. This detects a
    // changed observation, without claiming a multi-row atomic snapshot.
    static String collect(List<FlagPolicy> fixed, Reader reader) throws IOException {
        if (fixed.size() < 2 || fixed.size() > 8) throw new IOException();
        var first = new ArrayList<Sample>(fixed.size());
        for (FlagPolicy cell : fixed) first.add(reader.read(cell));
        StringBuilder result = new StringBuilder(fixed.size());
        for (int i = 0; i < fixed.size(); i++) {
            Sample item = first.get(i);
            if (item == null || !item.equals(reader.read(fixed.get(i)))) throw new IOException();
            result.append(item.value() ? '1' : '0');
        }
        return result.toString();
    }
}
