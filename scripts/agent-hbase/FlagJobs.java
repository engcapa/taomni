package com.taomni.agent.hbase;

import java.io.IOException;
import java.nio.channels.FileChannel;
import java.nio.file.FileSystems;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.attribute.PosixFileAttributes;
import java.nio.file.attribute.PosixFilePermissions;
import java.util.Set;
import java.util.concurrent.TimeUnit;
import static java.nio.file.LinkOption.NOFOLLOW_LINKS;
import static java.nio.file.StandardOpenOption.*;
import static java.nio.file.attribute.PosixFilePermission.*;

/** One fixed service assignment. Durable reservations survive an interrupted response. */
final class FlagJobs {
    interface Reserve {
        void once(String id) throws IOException;
    }
    private final Reserve reserve;
    private Job running;

    static final class Job {
        private final String id;
        private final long start = System.nanoTime();
        private volatile boolean stopped;

        private Job(String id) {
            this.id = id;
        }
        boolean active() {
            return !stopped && !Thread.currentThread().isInterrupted()
                    && System.nanoTime() - start < TimeUnit.SECONDS.toNanos(12);
        }
    }

    FlagJobs(Reserve reserve) {
        this.reserve = reserve;
    }
    synchronized Job begin(String id) throws IOException {
        if (!FlagSetPolicy.uuid(id)) throw new IOException();
        reserve.once(id);
        if (running != null) throw new IOException();
        running = new Job(id);
        return running;
    }
    synchronized void cancel(String id) throws IOException {
        if (!FlagSetPolicy.uuid(id)) throw new IOException();
        if (running != null && running.id.equals(id)) {
            running.stopped = true;
        } else {
            // DELETE can win the race against the matching POST.
            reserve.once(id);
        }
    }
    synchronized boolean finish(Job job) {
        if (job == null || job != running) return false;
        running = null;
        return job.active();
    }

    private static Object key(Path root) throws IOException {
        if (!root.isAbsolute() || !root.toRealPath().equals(root)) throw new IOException();
        var users = FileSystems.getDefault().getUserPrincipalLookupService();
        var me = users.lookupPrincipalByName(System.getProperty("user.name"));
        var admin = users.lookupPrincipalByName("root");
        if (admin.equals(me)) throw new IOException();
        for (Path p = root.getParent(); p != null; p = p.getParent()) {
            var info = Files.readAttributes(p, PosixFileAttributes.class, NOFOLLOW_LINKS);
            if (!info.isDirectory() || (!me.equals(info.owner()) && !admin.equals(info.owner()))
                    || info.permissions().contains(GROUP_WRITE) || info.permissions().contains(OTHERS_WRITE)) {
                throw new IOException();
            }
        }
        var attrs = Files.readAttributes(root, PosixFileAttributes.class, NOFOLLOW_LINKS);
        if (!attrs.isDirectory() || !attrs.owner().equals(me) || attrs.fileKey() == null
                || !attrs.permissions().equals(PosixFilePermissions.fromString("rwx------"))) {
            throw new IOException();
        }
        return attrs.fileKey();
    }

    static FlagJobs privateStore(Path root) throws IOException {
        Object original = key(root);
        var privateFile = PosixFilePermissions.asFileAttribute(PosixFilePermissions.fromString("rw-------"));
        return new FlagJobs(id -> {
            if (!original.equals(key(root))) throw new IOException();
            try (var parent = FileChannel.open(root, READ, NOFOLLOW_LINKS);
                    var file = FileChannel.open(root.resolve(id), Set.of(CREATE_NEW, WRITE, NOFOLLOW_LINKS), privateFile)) {
                file.force(true);
                parent.force(true);
            }
            if (!original.equals(key(root))) throw new IOException();
        });
    }
}
