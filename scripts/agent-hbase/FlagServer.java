package com.taomni.agent.hbase;

import com.sun.net.httpserver.Headers;
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpsConfigurator;
import com.sun.net.httpserver.HttpsParameters;
import com.sun.net.httpserver.HttpsServer;
import java.io.IOException;
import java.io.InputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.List;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.Semaphore;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import javax.net.ssl.KeyManagerFactory;
import javax.net.ssl.SSLContext;

/**
 * One separately deployed, private HTTPS endpoint per configured HBase
 * status cell. No REST proxy, user-supplied path or administrative API.
 */
public final class FlagServer {
    private final FlagPolicy policy;
    private final HBaseReader reader;
    private final byte[] tokenDigest;
    private final Semaphore capacity = new Semaphore(1);

    private static String config(String field) {
        String value = System.getenv("TAOMNI_HBASE_" + field);
        if (value == null || value.isBlank() || value.length() > 1024 || !value.equals(value.trim())) {
            throw new IllegalArgumentException("Missing service configuration");
        }
        return value;
    }

    private FlagServer() throws IOException {
        policy = new FlagPolicy(config("SERVICE_ID"), config("ENVIRONMENT"), config("PRINCIPAL"),
                config("NAMESPACE"), config("TABLE"), config("ROW"), config("FAMILY"), config("QUALIFIER"));
        String digest = config("TOKEN_SHA256");
        if (!digest.matches("[a-f0-9]{64}") || digest.equals("0".repeat(64))) {
            throw new IllegalArgumentException("Invalid service credential digest");
        }
        tokenDigest = HexFormat.of().parseHex(digest);
        reader = new HBaseReader(policy, config("KERBEROS_PRINCIPAL"));
    }

    private static String one(Headers headers, String key) {
        List<String> values = headers.get(key);
        return values != null && values.size() == 1 ? values.get(0) : null;
    }

    private boolean allowed(HttpExchange call, String nonce) {
        Headers headers = call.getRequestHeaders();
        return call.getRequestMethod().equals("GET") && call.getProtocol().equals("HTTP/1.1")
                && FlagPolicy.PATH.equals(call.getRequestURI().toASCIIString())
                && headers.size() <= 16
                && !headers.containsKey("Proxy-Authorization")
                && !headers.containsKey("Transfer-Encoding")
                && !headers.containsKey("Cookie") && !headers.containsKey("Origin")
                && !headers.containsKey("Content-Encoding")
                && (!headers.containsKey("Content-Length") || "0".equals(one(headers, "Content-Length")))
                && FlagPolicy.MEDIA.equals(one(headers, "Accept"))
                && FlagPolicy.validNonce(nonce)
                && policy.digest().equals(one(headers, "X-Taomni-Scope"))
                && FlagPolicy.accepts(tokenDigest, one(headers, "Authorization"));
    }

    private void get(HttpExchange call) throws IOException {
        try (call) {
            Headers reply = call.getResponseHeaders();
            reply.set("Cache-Control", "no-store");
            reply.set("Connection", "close");
            String nonce = one(call.getRequestHeaders(), "X-Taomni-Nonce");
            if (!allowed(call, nonce)) {
                call.sendResponseHeaders(403, -1);
                return;
            }
            if (!capacity.tryAcquire()) {
                call.sendResponseHeaders(503, -1);
                return;
            }
            try {
                byte[] result;
                try {
                    result = policy.response(nonce, reader.read());
                } catch (IOException | RuntimeException denied) {
                    // Never relay a native error, row, credential or cell.
                    call.sendResponseHeaders(403, -1);
                    return;
                }
                reply.set("Content-Type", FlagPolicy.MEDIA);
                call.sendResponseHeaders(200, result.length);
                call.getResponseBody().write(result);
            } finally {
                capacity.release();
            }
        }
    }

    private static SSLContext tls() throws Exception {
        KeyStore keys = KeyStore.getInstance("PKCS12");
        Path file = Path.of(config("KEYSTORE"));
        if (!file.isAbsolute() || !file.toRealPath().equals(file) || !Files.isRegularFile(file)) {
            throw new IOException("Invalid service key store");
        }
        char[] password = config("KEYSTORE_PASSWORD").toCharArray();
        try (InputStream input = Files.newInputStream(file)) {
            keys.load(input, password);
            if (keys.size() != 1 || !keys.isKeyEntry(keys.aliases().nextElement())) {
                throw new IOException("Expected one TLS identity");
            }
            KeyManagerFactory factory = KeyManagerFactory.getInstance(KeyManagerFactory.getDefaultAlgorithm());
            factory.init(keys, password);
            SSLContext context = SSLContext.getInstance("TLS");
            context.init(factory.getKeyManagers(), null, null);
            return context;
        } finally {
            Arrays.fill(password, '\0');
        }
    }

    private void start() throws Exception {
        String raw = config("BIND");
        if (!raw.matches("[0-9]{1,3}(\\.[0-9]{1,3}){3}")) throw new IOException("Invalid bind address");
        InetAddress local = InetAddress.getByName(raw);
        if (!local.getHostAddress().equals(raw) || !(local.isLoopbackAddress() || local.isSiteLocalAddress())) {
            throw new IOException("Private bind address required");
        }
        int port = Integer.parseInt(config("PORT"));
        if (port <= 0 || port > 65535) throw new IOException("Invalid bind port");
        SSLContext context = tls();
        HttpsServer server = HttpsServer.create(new InetSocketAddress(local, port), 8);
        server.setHttpsConfigurator(new HttpsConfigurator(context) {
            @Override
            public void configure(HttpsParameters parameters) {
                var tls = context.getDefaultSSLParameters();
                tls.setProtocols(new String[]{"TLSv1.3", "TLSv1.2"});
                parameters.setSSLParameters(tls);
            }
        });
        ThreadPoolExecutor threads = new ThreadPoolExecutor(
                2, 2, 0, TimeUnit.SECONDS, new ArrayBlockingQueue<>(8));
        server.setExecutor(threads);
        server.createContext(FlagPolicy.PATH, this::get);
        Runtime.getRuntime().addShutdownHook(new Thread(() -> {
            server.stop(0);
            threads.shutdownNow();
        }));
        server.start();
    }

    public static void main(String[] args) {
        try {
            if (args.length != 0) throw new IllegalArgumentException();
            System.setProperty("sun.net.httpserver.maxReqTime", "12");
            System.setProperty("sun.net.httpserver.maxRspTime", "12");
            new FlagServer().start();
        } catch (Exception problem) {
            System.err.println("HBase flag service unavailable. Check private configuration and cluster access.");
            System.exit(1);
        }
    }
}
