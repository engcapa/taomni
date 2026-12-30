package com.taomni.agent.hbase;

import java.io.IOException;
import java.nio.charset.StandardCharsets;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.List;
import java.util.function.BooleanSupplier;
import java.util.function.Function;
import org.apache.hadoop.conf.Configuration;
import org.apache.hadoop.hbase.Cell;
import org.apache.hadoop.hbase.CellUtil;
import org.apache.hadoop.hbase.HBaseConfiguration;
import org.apache.hadoop.hbase.HConstants;
import org.apache.hadoop.hbase.TableName;
import org.apache.hadoop.hbase.client.Admin;
import org.apache.hadoop.hbase.client.Connection;
import org.apache.hadoop.hbase.client.ConnectionFactory;
import org.apache.hadoop.hbase.client.Get;
import org.apache.hadoop.hbase.client.Result;
import org.apache.hadoop.hbase.client.Table;
import org.apache.hadoop.hbase.client.security.SecurityCapability;
import org.apache.hadoop.hbase.security.User;
import org.apache.hadoop.hbase.security.access.Permission;
import org.apache.hadoop.hbase.security.access.Permission.Action;
import org.apache.hadoop.security.UserGroupInformation;

/** Operator-side service identity only. No client-selected principals or impersonation. */
final class HBaseReader {
    private final FlagPolicy policy;
    private final TableName table;
    private final byte[] key;
    private final byte[] family;
    private final byte[] qualifier;
    private final String expectedPrincipal;
    private final Configuration config;
    private final List<Permission> checks;

    HBaseReader(FlagPolicy policy, String expectedPrincipal) throws IOException {
        this.policy = policy;
        this.expectedPrincipal = expectedPrincipal;
        this.table = TableName.valueOf(policy.namespace(), policy.table());
        this.key = ascii(policy.row());
        this.family = ascii(policy.family());
        this.qualifier = ascii(policy.qualifier());
        this.config = HBaseConfiguration.create();
        if (!"kerberos".equalsIgnoreCase(config.getTrimmed("hadoop.security.authentication", ""))
                || !"kerberos".equalsIgnoreCase(config.getTrimmed("hbase.security.authentication", ""))
                || !"privacy".equalsIgnoreCase(config.getTrimmed("hbase.rpc.protection", ""))
                || config.getBoolean("hbase.ipc.client.fallback-to-simple-auth-allowed", false)
                || !config.getBoolean("hbase.security.authorization", false)) {
            throw denied();
        }
        config.setInt("hbase.client.retries.number", 1);
        config.setInt("hbase.rpc.timeout", 2500);
        config.setInt("hbase.rpc.read.timeout", 2500);
        config.setInt("hbase.client.operation.timeout", 4000);
        config.setInt("hbase.client.meta.operation.timeout", 4000);
        config.setInt("hbase.client.primaryCallTimeout.get", 2500000);
        UserGroupInformation.setConfiguration(config);
        checkUser();
        this.checks = permissions();
    }

    private static byte[] ascii(String value) {
        return value.getBytes(StandardCharsets.US_ASCII);
    }

    private static IOException denied() {
        return new IOException("The selected HBase status is unavailable");
    }

    private void checkUser() throws IOException {
        UserGroupInformation current = UserGroupInformation.getCurrentUser();
        if (!UserGroupInformation.isSecurityEnabled() || current.getRealUser() != null
                || current.getAuthenticationMethod() != UserGroupInformation.AuthenticationMethod.KERBEROS
                || !current.hasKerberosCredentials()
                || !expectedPrincipal.equals(current.getUserName())
                || !policy.principal().equals(current.getShortUserName())
                || !expectedPrincipal.equals(User.getCurrent().getName())) {
            throw denied();
        }
    }

    private List<Permission> permissions() {
        List<Permission> requested = new ArrayList<>(25);
        for (int scope = 0; scope < 5; ++scope) {
            for (Action action : List.of(Action.READ, Action.WRITE, Action.EXEC, Action.CREATE, Action.ADMIN)) {
                Permission.Builder builder = switch (scope) {
                    case 0 -> Permission.newBuilder();
                    case 1 -> Permission.newBuilder(policy.namespace());
                    case 2 -> Permission.newBuilder(table);
                    case 3 -> Permission.newBuilder(table).withFamily(family);
                    default -> Permission.newBuilder(table).withFamily(family).withQualifier(qualifier);
                };
                requested.add(builder.withActions(action).build());
            }
        }
        return List.copyOf(requested);
    }

    private void authorize(Admin admin, boolean strict) throws IOException {
        checkUser();
        List<SecurityCapability> supported = admin.getSecurityCapabilities();
        if (!supported.contains(SecurityCapability.SECURE_AUTHENTICATION)
                || !supported.contains(SecurityCapability.AUTHORIZATION)) {
            throw denied();
        }
        List<Boolean> results = admin.hasUserPermissions(checks);
        if (!(strict ? FlagPolicy.qualifierOnly(results) : FlagPolicy.permits(results))) throw denied();
    }

    boolean read() throws IOException {
        checkUser();
        // A fresh native connection is scoped to this call and always closed.
        try (Connection connection = ConnectionFactory.createConnection(config);
                Admin admin = connection.getAdmin()) {
            authorize(admin, false);
            boolean value;
            try (Table source = connection.getTable(table)) {
                value = cell(source, key).value();
            }
            authorize(admin, false);
            return value;
        }
    }

    private FlagPolicy.Sample cell(Table source, byte[] key) throws IOException {
        Get get = new Get(key).addColumn(family, qualifier)
                .readVersions(1).setCacheBlocks(false);
        Result result = source.get(get);
        if (result == null || result.isStale() || result.mayHaveMoreCellsInRow()
                || result.size() != 1 || !Arrays.equals(key, result.getRow())) {
            throw denied();
        }
        Cell cell = result.rawCells()[0];
        if (!Arrays.equals(CellUtil.cloneRow(cell), key) || !CellUtil.matchingColumn(cell, family, qualifier)
                || cell.getTimestamp() < 0 || cell.getTimestamp() == HConstants.LATEST_TIMESTAMP
                || cell.getValueLength() < 4 || cell.getValueLength() > 5) {
            throw denied();
        }
        return new FlagPolicy.Sample(FlagPolicy.flag(CellUtil.cloneValue(cell)), cell.getTimestamp());
    }

    private void verify(Connection connection, Admin admin, String cluster,
            Function<Connection, String> clusterId, BooleanSupplier current)
            throws IOException {
        if (!current.getAsBoolean() || !cluster.equals(clusterId.apply(connection))) throw denied();
        authorize(admin, true);
        if (!current.getAsBoolean()) throw denied();
    }

    // Only the operator's registered keys in one dedicated qualifier can
    // be requested. No client, REST route or Worker supplies a row.
    String group(List<FlagPolicy> fixed, String cluster,
            Function<Connection, String> clusterId, BooleanSupplier current) throws IOException {
        if (!current.getAsBoolean() || fixed.isEmpty() || !policy.equals(fixed.get(0))) throw denied();
        for (FlagPolicy row : fixed) {
            var sameColumn = new FlagPolicy(policy.service(), policy.environment(), policy.principal(),
                    policy.namespace(), policy.table(), row.row(), policy.family(), policy.qualifier());
            if (!sameColumn.equals(row)) throw denied();
        }
        checkUser();
        if (!current.getAsBoolean()) throw denied();
        try (Connection connection = ConnectionFactory.createConnection(config);
                Admin admin = connection.getAdmin()) {
            verify(connection, admin, cluster, clusterId, current);
            String bits;
            try (Table source = connection.getTable(table)) {
                bits = FlagPolicy.collect(fixed, row -> {
                    verify(connection, admin, cluster, clusterId, current);
                    FlagPolicy.Sample value = cell(source, ascii(row.row()));
                    if (!current.getAsBoolean()) throw denied();
                    return value;
                });
            }
            verify(connection, admin, cluster, clusterId, current);
            return bits;
        }
    }
}
