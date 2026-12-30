"""Exact Oracle 19c metadata reader. There is no application SQL parameter."""
import datetime as dt
import hashlib
import json
import re
import ssl
import uuid

VERSION = "3.4.2"
DRIVER = "python-oracledb/" + VERSION
IDENTITY = """SELECT
    SYS_CONTEXT('USERENV','SESSION_USER'), SYS_CONTEXT('USERENV','CURRENT_USER'),
    SYS_CONTEXT('USERENV','CURRENT_SCHEMA'), SYS_CONTEXT('USERENV','SESSION_USERID'),
    SYS_CONTEXT('USERENV','AUTHENTICATION_METHOD'), SYS_CONTEXT('USERENV','SERVICE_NAME'),
    SYS_CONTEXT('USERENV','DB_UNIQUE_NAME'), SYS_CONTEXT('USERENV','INSTANCE_NAME'),
    SYS_CONTEXT('USERENV','CON_NAME'), SYS_CONTEXT('USERENV','NETWORK_PROTOCOL'),
    SYS_CONTEXT('USERENV','IP_ADDRESS'), SYS_CONTEXT('USERENV','PROXY_USER'),
    SYS_CONTEXT('USERENV','ISDBA'), SYS_CONTEXT('USERENV','IDENTIFICATION_TYPE')
    FROM SYS.DUAL"""
VERSION_SQL = """SELECT VERSION_FULL FROM SYS.PRODUCT_COMPONENT_VERSION
                 WHERE PRODUCT LIKE 'Oracle Database%'"""
USER_IDS = """SELECT USERNAME, USER_ID FROM SYS.ALL_USERS
              WHERE USERNAME IN (:principal, :owner)
                AND COMMON='NO' AND INHERITED='NO' AND ORACLE_MAINTAINED='N'"""
PRIVILEGES = (
    ("SELECT ROLE FROM SYS.SESSION_ROLES", []),
    ("SELECT GRANTED_ROLE FROM SYS.USER_ROLE_PRIVS", []),
    ("SELECT OBJECT_ID FROM SYS.USER_OBJECTS", []),
    ("SELECT COLUMN_NAME FROM SYS.USER_COL_PRIVS_RECD", []),
    ("SELECT PRIVILEGE FROM SYS.SESSION_PRIVS", [("CREATE SESSION",)]),
    ("SELECT PRIVILEGE, ADMIN_OPTION, COMMON, INHERITED FROM SYS.USER_SYS_PRIVS",
     [("CREATE SESSION", "NO", "NO", "NO")]),
)
READ_PRIV = """SELECT OWNER, TABLE_NAME, GRANTOR, PRIVILEGE, GRANTABLE, COMMON,
               INHERITED, TYPE FROM SYS.USER_TAB_PRIVS_RECD"""
OTHER_GRANT = """SELECT GRANTEE FROM SYS.ALL_TAB_PRIVS WHERE TABLE_SCHEMA=:owner
                 AND TABLE_NAME=:selected AND GRANTEE='PUBLIC'"""
COL_GRANT = """SELECT GRANTEE FROM SYS.ALL_COL_PRIVS WHERE TABLE_SCHEMA=:owner
               AND TABLE_NAME=:selected AND GRANTEE='PUBLIC'"""
OBJECT = """SELECT OBJECT_ID, DATA_OBJECT_ID, CREATED, LAST_DDL_TIME
            FROM SYS.ALL_OBJECTS WHERE OWNER=:owner AND OBJECT_NAME=:selected
              AND OBJECT_TYPE='TABLE' AND SUBOBJECT_NAME IS NULL AND STATUS='VALID'
              AND TEMPORARY='N' AND GENERATED='N' AND SECONDARY='N'
              AND ORACLE_MAINTAINED='N'"""
TABLE = """SELECT READ_ONLY, TEMPORARY, PARTITIONED, EXTERNAL, NESTED,
           SECONDARY, IOT_TYPE, CLUSTER_NAME, STATUS
           FROM SYS.ALL_TABLES WHERE OWNER=:owner AND TABLE_NAME=:selected"""
COLUMNS = """SELECT COLUMN_ID, INTERNAL_COLUMN_ID, SEGMENT_COLUMN_ID,
             COLUMN_NAME, DATA_TYPE, DATA_LENGTH, DATA_PRECISION, DATA_SCALE,
             CHAR_USED, NULLABLE, HIDDEN_COLUMN, VIRTUAL_COLUMN,
             USER_GENERATED, IDENTITY_COLUMN, DATA_TYPE_OWNER
             FROM SYS.ALL_TAB_COLS WHERE OWNER=:owner AND TABLE_NAME=:selected
             ORDER BY INTERNAL_COLUMN_ID"""

class Refused(Exception):
    """No driver errors or database values belong in an HTTP error body."""


def require(value):
    if not value:
        raise Refused()


def fields(value, keys):
    require(type(value) is dict and set(value) == set(keys.split()))


def unique(pairs):
    out = dict(pairs)
    require(len(out) == len(pairs))
    return out


def identity(name):
    require(type(name) is str and re.fullmatch("[a-z][a-z0-9_]{0,29}", name))
    require(not name.startswith(("sys", "ora_", "pg_", "cdb_", "pdb_", "v_")))
    require(name not in {"admin", "public", "outln", "xdb", "dbsnmp", "guest",
                         "hr", "audsys", "ctsys", "anonymous"})


def exact_hash(value):
    require(type(value) is str and re.fullmatch("[a-f0-9]{64}", value)
            and value != "0" * 64)


def uuid4(value):
    parsed = uuid.UUID(value)
    require(parsed.version == 4 and str(parsed) == value)
    return value


def timestamp(value):
    return dt.datetime.strptime(value, "%Y-%m-%d %H:%M:%S")


def parse(raw, pem):
    row = json.loads(raw, object_pairs_hook=unique)
    fields(row, "targetRef host principal database schema table columns oracle")
    exact_hash(row["targetRef"])
    host = row["host"]
    require(len(host) <= 63 and "." in host and re.search("[a-z]", host.rsplit(".", 1)[1]))
    require(all(re.fullmatch("[a-z0-9](?:[a-z0-9-]*[a-z0-9])?", part)
                for part in host.split(".")))
    p = row["oracle"]
    fields(p, """release serviceId sessionPort rootSha256 certificateSha256
                 tokenSha256 databaseRootSha256 dbUniqueName instanceName pdbName
                 userId ownerId objectId dataObjectId createdAt lastDdlAt columns""")
    require(re.fullmatch(r"19\.[2-9][0-9]\.0\.0\.0", p["release"]))
    require(type(p["sessionPort"]) is int and p["sessionPort"] == 2484)
    uuid4(p["serviceId"])
    digests = [p[k] for k in ("rootSha256", "certificateSha256",
                              "tokenSha256", "databaseRootSha256")]
    for value in digests:
        exact_hash(value)
    require(len(set(digests)) == 4)
    require(pem.count(b"BEGIN CERTIFICATE") == 1 and b"PRIVATE KEY" not in pem
            and hashlib.sha256(pem).hexdigest() == p["databaseRootSha256"])
    for key in ("userId", "ownerId", "objectId", "dataObjectId"):
        require(type(p[key]) is int and 0 < p[key] <= 4294967295)
    require(p["userId"] != p["ownerId"])
    require(timestamp(p["createdAt"]) <= timestamp(p["lastDdlAt"]))
    names = row["columns"]
    require(type(names) is list and 1 <= len(names) <= 32 and len(set(names)) == len(names))
    require(type(p["columns"]) is list and len(p["columns"]) == len(names))
    for value in [row["principal"], row["database"], row["schema"], row["table"],
                  p["instanceName"], p["pdbName"], p["dbUniqueName"], *names]:
        identity(value)
    require(len(p["instanceName"]) <= 16 and row["principal"].startswith("or_")
            and len(row["principal"]) >= 4 and row["principal"] != row["schema"])
    for shape in p["columns"]:
        fields(shape, "dataType maxBytes precision nullable")
        require(type(shape["nullable"]) is bool and type(shape["maxBytes"]) is int
                and type(shape["precision"]) is int)
        size, digits = shape["maxBytes"], shape["precision"]
        require({"date": size == 7 and digits == 0,
                 "number": size == 22 and 1 <= digits <= 18,
                 "char": 1 <= size <= 2000 and digits == 0,
                 "varchar2": 1 <= size <= 4000 and digits == 0}.get(shape["dataType"]))
    return row


def fields_for(row):
    for pos, (name, shape) in enumerate(zip(row["columns"], row["oracle"]["columns"],
                                           strict=True), 1):
        kind = shape["dataType"]
        yield (pos, pos, pos, name.upper(), kind.upper(), shape["maxBytes"],
               shape["precision"] or None, 0 if kind == "number" else None,
               "B" if kind in ("char", "varchar2") else None,
               "Y" if shape["nullable"] else "N", "NO", "NO", "YES", "NO", None)


def inspect(cursor, job, row):
    """Closed statement set. None of the owner/table names enter SQL text."""
    p = row["oracle"]
    principal, owner, table = (row[k].upper() for k in ("principal", "schema", "table"))
    selected = {"owner": owner, "selected": table}
    cursor.arraysize = 33
    cursor.prefetchrows = 33

    def read(statement, bindings=None, limit=2):
        job.check()
        cursor.execute(statement, bindings or {})
        job.check()
        rows = cursor.fetchmany(limit)
        job.check()
        return rows

    actual = read(IDENTITY)
    require(len(actual) == 1)
    session = actual[0]
    require(session[:5] == (principal, principal, principal, str(p["userId"]), "PASSWORD"))
    require(tuple(x.lower() for x in session[5:10]) ==
            (row["database"], p["dbUniqueName"], p["instanceName"], p["pdbName"], "tcps"))
    require(session[10:] == ("127.0.0.1", None, "FALSE", "LOCAL"))
    require(read(VERSION_SQL) == [(p["release"],)])
    ids = read(USER_IDS, {"principal": principal, "owner": owner}, 3)
    require(len(ids) == 2 and set(ids) == {(principal, p["userId"]), (owner, p["ownerId"])})
    for statement, expected in PRIVILEGES:
        require(read(statement) == expected)
    require(read(READ_PRIV) == [(owner, table, owner, "READ", "NO", "NO", "NO", "TABLE")])
    require(read(OTHER_GRANT, selected) == [] and read(COL_GRANT, selected) == [])
    require(read(OBJECT, selected) == [(p["objectId"], p["dataObjectId"],
                                        timestamp(p["createdAt"]), timestamp(p["lastDdlAt"]))])
    require(read(TABLE, selected) ==
            [("YES", "N", "NO", "NO", "NO", "N", None, None, "VALID")])
    actual = read(COLUMNS, selected, 33)
    require(actual == list(fields_for(row)))


def observe(driver, job, row, pem, password):
    """Two fresh transaction snapshots. Never publish until close has returned."""
    require(driver.__version__ == VERSION and driver.is_thin_mode())
    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
    ctx.minimum_version = ssl.TLSVersion.TLSv1_2
    ctx.load_verify_locations(cadata=pem.decode("ascii"))
    require(ctx.verify_mode == ssl.CERT_REQUIRED and ctx.check_hostname)
    job.check()
    # A dedicated, single-instance listener and OS loopback egress policy are
    # required. Neither the client nor a database redirect may select a host.
    login = driver.connect(
        user=row["principal"].upper(), password=password, host="127.0.0.1",
        port=2484, protocol="tcps", service_name=row["database"],
        ssl_context=ctx, ssl_server_dn_match=True, ssl_server_cert_dn="CN=" + row["host"],
        server_type="dedicated", tcp_connect_timeout=2, retry_count=0,
        disable_oob=True, stmtcachesize=0,
    )
    try:
        require(login.thin)
        login.call_timeout = 1500
        login.autocommit = False
        for _ in range(2):
            job.attach(login)
            try:
                with login.cursor() as cursor:
                    job.check()
                    cursor.execute("SET TRANSACTION READ ONLY")
                    inspect(cursor, job, row)
            finally:
                # Never race Connection.cancel() against rollback or close.
                job.detach()
                login.rollback()
            job.check()
    finally:
        login.close()
    job.check()
