package com.taomni.agent.hbase;

import com.sun.net.httpserver.Headers;
import java.io.IOException;
import java.util.ArrayList;
import java.util.Collections;
import java.util.HashSet;
import java.util.List;
import java.util.concurrent.atomic.AtomicInteger;

public final class FlagSetPolicyTest {
    private static final String ID = "416a337e-4cd6-4002-9bda-ac1b1720e2bd";
    private static final String NEXT = "28d6194d-e178-44d3-8a3a-a4a0119e6622";
    private static final String SCOPE = "6d05ba33f374c9707de2b6413a613fd45b25b18be9462b6ceb2dde2655e66e63";
    private static final String CELLS = "status_build=flag_alpha,status_tests=flag_beta";
    private static final String SAMPLE = "a".repeat(64);

    private static void check(boolean ok) {
        if (!ok) throw new AssertionError("HBase public flag contract failed");
    }
    interface Example { void run() throws IOException; }
    private static void denied(Example attempt) {
        try {
            attempt.run();
            throw new AssertionError("Expected rejection");
        } catch (IllegalArgumentException | IOException expected) {
            // Expected operator input or live evidence rejection.
        }
    }
    private static FlagSetPolicy policy(String cells) {
        return new FlagSetPolicy("25b6d9671f6c460d9d1f921bdf8051db", "flags.invalid", "test",
                "1d85eaa6-a721-4d08-b497-9896982434ea", "hb_watch", "hb_watch@EXAMPLE.TEST",
                "public_qa", "flags_demo", "b".repeat(64), "c".repeat(64), FlagSetPolicy.hash(SAMPLE),
                "d".repeat(64), FlagSetPolicy.parse(cells));
    }
    private static Headers headers(FlagSetPolicy p) {
        Headers h = new Headers();
        h.set("Host", "flags.invalid:9443");
        h.set("Authorization", "Bearer " + SAMPLE);
        h.set("Accept", FlagSetPolicy.MEDIA);
        h.set("Cache-Control", "no-store");
        h.set("Content-Length", "0");
        h.set("X-Taomni-Operation", ID);
        h.set("X-Taomni-Target", p.target());
        h.set("X-Taomni-Service", p.service());
        h.set("X-Taomni-Scope", p.digest());
        return h;
    }
    private static void contract(FlagSetPolicy p) {
        check(SCOPE.equals(p.digest()));
        check(!SCOPE.equals(policy("status_tests=flag_beta,status_build=flag_alpha").digest()));
        check(p.reply(ID, "10").length == 170);
        for (String selector : List.of(CELLS + ",", "status_tests=flag_beta",
                CELLS.replace("flag_beta", "flag_alpha"), CELLS.replace("status_build", "status_tests"),
                CELLS.replace("status_tests", "flag_beta"), CELLS.replace("alpha", "*"),
                CELLS.replace("alpha", "alpha\n"), CELLS.replace("tests", "0"))) {
            denied(() -> policy(selector));
        }
        for (String method : List.of("POST", "DELETE")) {
            check(ID.equals(p.authenticate(method, FlagSetPolicy.PATH, "HTTP/1.1", headers(p))));
            denied(() -> p.authenticate(method, FlagPolicy.PATH, "HTTP/1.1", headers(p)));
            denied(() -> p.authenticate(method, FlagSetPolicy.PATH + "?row=x", "HTTP/1.1", headers(p)));
            for (String name : headers(p).keySet()) {
                Headers h = headers(p);
                h.add(name, h.getFirst(name));
                denied(() -> p.authenticate(method, FlagSetPolicy.PATH, "HTTP/1.1", h));
                h.set(name, "wrong");
                denied(() -> p.authenticate(method, FlagSetPolicy.PATH, "HTTP/1.1", h));
            }
        }
    }
    private static void reads(FlagSetPolicy p) throws IOException {
        List<Boolean> acl = new ArrayList<>(Collections.nCopies(25, false));
        acl.set(20, true);
        check(FlagPolicy.qualifierOnly(acl));
        for (int i = 0; i < acl.size(); i++) {
            acl.set(i, i != 20);
            check(!FlagPolicy.qualifierOnly(acl));
            acl.set(i, i == 20);
        }
        acl.set(15, true);
        check(FlagPolicy.permits(acl) && !FlagPolicy.qualifierOnly(acl));
        List<String> visits = new ArrayList<>();
        check("10".equals(FlagPolicy.collect(p.cells(), item -> {
            visits.add(item.row());
            return new FlagPolicy.Sample(item.row().equals("flag_alpha"), 12);
        })));
        check(visits.equals(List.of("flag_alpha", "flag_beta", "flag_alpha", "flag_beta")));
        for (String cause : List.of("value", "timestamp", "cancel", "missing")) {
            AtomicInteger count = new AtomicInteger();
            denied(() -> FlagPolicy.collect(p.cells(), item -> {
                if (count.incrementAndGet() < 4) return new FlagPolicy.Sample(true, 13);
                return switch (cause) {
                    case "timestamp" -> new FlagPolicy.Sample(true, 14);
                    case "value" -> new FlagPolicy.Sample(false, 13);
                    case "missing" -> null;
                    default -> throw new IOException();
                };
            }));
        }
    }
    private static void jobs() throws IOException {
        var reserved = new HashSet<String>();
        FlagJobs.Reserve guard = id -> {
            if (!reserved.add(id)) throw new IOException();
        };
        var jobs = new FlagJobs(guard);
        var first = jobs.begin(ID);
        check(first.active());
        denied(() -> jobs.begin(ID));
        jobs.cancel(ID);
        check(!first.active() && !jobs.finish(first));
        denied(() -> new FlagJobs(guard).begin(ID));
        jobs.cancel(NEXT);
        denied(() -> jobs.begin(NEXT));
        var third = jobs.begin("00000000-0000-4000-8000-000000000001");
        check(jobs.finish(third));
        check(!jobs.finish(third));
        denied(() -> jobs.begin(".."));
    }
    public static void main(String[] args) throws IOException {
        var policy = policy(CELLS);
        contract(policy);
        reads(policy);
        jobs();
        System.out.println("HBase grouped flag contract passed");
    }
}
