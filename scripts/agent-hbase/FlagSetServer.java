package com.taomni.agent.hbase;

import com.sun.net.httpserver.Headers;
import com.sun.net.httpserver.HttpExchange;
import com.sun.net.httpserver.HttpsConfigurator;
import com.sun.net.httpserver.HttpsParameters;
import com.sun.net.httpserver.HttpsServer;
import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.security.cert.CertificateFactory;
import java.io.InputStream;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.file.Files;
import java.nio.file.Path;
import java.security.KeyStore;
import java.util.Arrays;
import java.util.HexFormat;
import java.util.concurrent.ArrayBlockingQueue;
import java.util.concurrent.ThreadPoolExecutor;
import java.util.concurrent.TimeUnit;
import javax.net.ssl.KeyManagerFactory;
import javax.net.ssl.SSLContext;

/** A private operator-managed HTTPS service, one policy per process.
 * The credential grants access only to the fixed public status group.
 */
public final class FlagSetServer {
    private final FlagSetPolicy policy;
    private final FlagJobs jobs;
    private final HBaseReader reader;

    private static String config(String field) {
        String value = System.getenv("TAOMNI_HBASE_FLAGS_" + field);
        if (value == null || value.isBlank() || value.length() > 1024 || !value.equals(value.trim())) {
            throw new IllegalArgumentException("Missing service configuration");
        }
        return value;
    }

    private FlagSetServer() throws IOException {
        policy = new FlagSetPolicy(config("SERVICE_ID"), config("HOST"), config("ENVIRONMENT"),
                config("CLUSTER_ID"), config("PRINCIPAL"), config("KERBEROS_PRINCIPAL"),
                config("NAMESPACE"), config("TABLE"), config("ROOT_SHA256"), config("CERTIFICATE_SHA256"),
                config("TOKEN_SHA256"), config("TARGET_REF"), FlagSetPolicy.parse(config("CELLS")));
        jobs = FlagJobs.privateStore(Path.of(config("RESERVATIONS")));
        reader = new HBaseReader(policy.cells().get(0), policy.kerberosPrincipal());
    }

    private byte[] read(String operation) throws IOException {
        FlagJobs.Job job = jobs.begin(operation);
        String bits;
        boolean deliver;
        try {
            // Keep the v1 single-cell build compatible with 2.4. The
            // group service requires the 2.5 cluster identity API.
            bits = reader.group(policy.cells(), policy.cluster(),
                    connection -> connection.getClusterId(), job::active);
        } finally {
            deliver = jobs.finish(job);
        }
        if (!deliver) throw new IOException();
        return policy.reply(operation, bits);
    }

    private void get(HttpExchange call) throws IOException {
        try (call) {
            Headers reply = call.getResponseHeaders();
            reply.set("Cache-Control", "no-store");
            reply.set("Connection", "close");
            byte[] result;
            try {
                String method = call.getRequestMethod();
                String operation = policy.authenticate(method, call.getRequestURI().toString(),
                        call.getProtocol(), call.getRequestHeaders());
                if (call.getRequestBody().read() != -1) throw new IOException();
                if ("DELETE".equals(method)) {
                    jobs.cancel(operation);
                    result = null;
                } else {
                    result = read(operation);
                }
            } catch (IOException | RuntimeException unavailable) {
                // Neither cluster errors nor partial values leave the service.
                call.sendResponseHeaders(403, -1);
                return;
            }
            if (result == null) {
                // Acknowledges receipt, never asserts an HBase RPC has stopped.
                call.sendResponseHeaders(204, -1);
                return;
            }
            reply.set("Content-Type", FlagSetPolicy.MEDIA);
            call.sendResponseHeaders(200, result.length);
            call.getResponseBody().write(result);
        }
    }

    private SSLContext tls() throws Exception {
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
            // The desktop pins the exact PEM bytes of the private root.
            // The leaf is pinned separately in DER format.
            Path pem = Path.of(config("ROOT_PEM_FILE"));
            if (!pem.isAbsolute() || !pem.toRealPath().equals(pem) || !Files.isRegularFile(pem)) {
                throw new IOException();
            }
            byte[] raw;
            try (var in = Files.newInputStream(pem)) {
                raw = in.readNBytes(32769);
            }
            if (raw.length > 32768 || !policy.root().equals(HexFormat.of().formatHex(FlagPolicy.sha256(raw)))) {
                throw new IOException();
            }
            var roots = CertificateFactory.getInstance("X.509").generateCertificates(new ByteArrayInputStream(raw));
            var chain = keys.getCertificateChain(keys.aliases().nextElement());
            if (chain == null || chain.length < 2
                    || !policy.leaf().equals(HexFormat.of().formatHex(FlagPolicy.sha256(chain[0].getEncoded())))
                    || roots.size() != 1 || !roots.contains(chain[chain.length - 1])) {
                throw new IOException("TLS identity mismatch");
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
        int port = 9443;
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
                4, 4, 0, TimeUnit.SECONDS, new ArrayBlockingQueue<>(8));
        server.setExecutor(threads);
        server.createContext(FlagSetPolicy.PATH, this::get);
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
            System.setProperty("sun.net.httpserver.maxRspTime", "15");
            new FlagSetServer().start();
        } catch (Exception problem) {
            System.err.println("HBase public status service unavailable. Check private configuration and cluster access.");
            System.exit(1);
        }
    }
}
