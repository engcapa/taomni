package com.taomni.agent.hbase;

import com.sun.net.httpserver.Headers;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.HashSet;
import java.util.HexFormat;
import java.util.List;
import java.util.Locale;
import java.util.Set;

/** Immutable operator configuration. Only a fresh operation ID comes from the approved client. */
record FlagSetPolicy(String service, String host, String environment, String cluster,
        String principal, String kerberosPrincipal, String namespace, String table, String root,
        String leaf, String token, String target, List<Label> entries) {
    static final String PATH = "/taomni/hbase/v2/flags";
    static final String MEDIA = "application/vnd.taomni.hbase-flags.v2";
    private static final Set<String> HEADERS = Set.of("host", "authorization", "accept",
            "cache-control", "content-length", "x-taomni-operation", "x-taomni-target",
            "x-taomni-service", "x-taomni-scope");

    record Label(String name, String row) {
        Label {
            check(name.matches("status_[a-z][a-z0-9_]{0,24}"));
            check(row.matches("flag_[a-z][a-z0-9_]{0,42}"));
        }
    }

    private static void check(boolean valid) {
        if (!valid) throw new IllegalArgumentException("Invalid public flag assignment");
    }
    static boolean uuid(String raw) {
        return raw != null && raw.matches("[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}");
    }
    static String hash(String value) {
        return HexFormat.of().formatHex(FlagPolicy.sha256(value.getBytes(StandardCharsets.US_ASCII)));
    }
    static boolean fingerprint(String value) {
        return value.matches("[a-f0-9]{64}") && !value.equals("0".repeat(64));
    }
    static List<Label> parse(String data) {
        List<Label> labels = new ArrayList<>();
        for (String item : data.split(",", -1)) {
            String[] pair = item.split("=", -1);
            check(pair.length == 2);
            labels.add(new Label(pair[0], pair[1]));
        }
        return List.copyOf(labels);
    }

    FlagSetPolicy {
        entries = List.copyOf(entries);
        check(entries.size() >= 2 && entries.size() <= 8);
        check(uuid(cluster));
        check(host.length() <= 63 && host.indexOf('.') > 0);
        String[] parts = host.split("\\.", -1);
        for (String part : parts) {
            check(part.matches("[a-z0-9-]+") && !part.startsWith("-") && !part.endsWith("-"));
        }
        check(parts[parts.length - 1].matches(".*[a-z].*"));
        check(principal.matches("hb_[a-z][a-z0-9_]{0,44}"));
        check(kerberosPrincipal.matches(principal + "@[A-Z][A-Z0-9.-]{0,126}"));
        check(namespace.matches("public_[a-z][a-z0-9_]{0,40}"));
        check(table.matches("flags_[a-z][a-z0-9_]{0,41}"));
        check(Set.of(root, leaf, token, hash(kerberosPrincipal), target)
                .stream().allMatch(FlagSetPolicy::fingerprint));
        Set<String> names = new HashSet<>();
        Set<String> rows = new HashSet<>();
        for (Label entry : entries) {
            check(names.add(entry.name()) && rows.add(entry.row()));
            new FlagPolicy(service, environment, principal, namespace, table, entry.row(), "pub", "enabled");
        }
    }

    List<FlagPolicy> cells() {
        return entries.stream().map(entry ->
                new FlagPolicy(service, environment, principal, namespace, table, entry.row(), "pub", "enabled")
        ).toList();
    }

    String digest() {
        List<String> fields = new ArrayList<>(List.of("taomni.hbase.flags.v2", service, host, "9443",
                environment, cluster, principal, hash(kerberosPrincipal), namespace, table,
                "pub", "enabled", root, leaf, token));
        for (Label item : entries) {
            fields.add(item.name());
            fields.add(item.row());
        }
        return hash(String.join("\0", fields));
    }

    String authenticate(String method, String resource, String version, Headers h) {
        check("POST".equals(method) || "DELETE".equals(method));
        check(PATH.equals(resource) && "HTTP/1.1".equals(version));
        check(h.size() == HEADERS.size());
        h.forEach((k, values) -> check(HEADERS.contains(k.toLowerCase(Locale.ROOT)) && values.size() == 1));
        check((host + ":9443").equals(h.getFirst("Host")) && MEDIA.equals(h.getFirst("Accept")));
        check("no-store".equals(h.getFirst("Cache-Control")) && "0".equals(h.getFirst("Content-Length")));
        check(target.equals(h.getFirst("X-Taomni-Target")) && digest().equals(h.getFirst("X-Taomni-Scope")));
        check(service.equals(h.getFirst("X-Taomni-Service")));
        String id = h.getFirst("X-Taomni-Operation");
        check(uuid(id) && !id.equals(cluster) && !id.replace("-", "").equals(service));
        String auth = h.getFirst("Authorization");
        check(auth != null && auth.matches("Bearer [a-f0-9]{64}") && fingerprint(auth.substring(7)));
        check(FlagPolicy.accepts(HexFormat.of().parseHex(token), auth));
        return id;
    }

    byte[] reply(String id, String bits) {
        check(uuid(id) && bits.length() == entries.size() && bits.matches("[01]+"));
        return (id + " " + target + " " + digest() + " " + bits + "\n").getBytes(StandardCharsets.US_ASCII);
    }
}
