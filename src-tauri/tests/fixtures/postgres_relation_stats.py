"""Disposable PostgreSQL 16 suite, imported only by the guarded loopback fixture."""
import json
import subprocess


TEST = ("orchestration::worker_sessions::tests::hosted::stats_cases::"
        "orchestration_native_postgres_catalog_stats_excludes_business_access_and_rejects_rewritten_objects")


def check(tool, root, port, client, original, test_env, restricted):
    def admin(sql):
        return tool("psql", "-X", "-qAt", "-h", root, "-p", port, "-U", "postgres", "-d", "geometry",
                    "-v", "ON_ERROR_STOP=1", input=sql, capture_output=True, text=True).stdout

    def pin():
        raw = admin("""
            SELECT d.oid::bigint,n.oid::bigint,c.oid::bigint,c.relfilenode::bigint
            FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid=c.relnamespace
            JOIN pg_catalog.pg_database d ON d.datname=current_database()
            WHERE n.nspname='public' AND c.relname='shapes' AND c.relkind='r';
        """)
        database, schema, relation, node = [int(n) for n in raw.strip().split("|")]
        if min(database, relation, node) < 16384 or schema != 2200:
            raise RuntimeError("unexpected disposable heap identity")
        return dict(databaseOid=database, namespaceOid=schema, relationOid=relation, fileNode=node)

    def run(case, registration):
        target = dict(original)
        if registration is not None:
            target.pop("columns")
            target["relationStats"] = registration
        selected = {**test_env, "TAOMNI_QA_PG_STATS_CASE": case,
                    "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target])}
        subprocess.run(["cargo", "test", "--locked", "--lib", TEST,
                        "--", "--ignored", "--exact", "--show-output", "--test-threads=1"],
                       env=selected, check=True, timeout=180)
        print(f"Checked PostgreSQL planner bands {case}", flush=True)

    for projection in ["shape_id", "name", "hidden", "*"]:
        attempt = subprocess.run(restricted + [f"SELECT {projection} FROM public.shapes WHERE false"],
                                 env=client, text=True, capture_output=True, timeout=10)
        if not attempt.returncode or "42501" not in attempt.stderr:
            raise RuntimeError("unexpected data access for catalog-only role")
    print("PostgreSQL planner role denied every application column (42501)", flush=True)
    # Only the external fixture administrator writes disposable source rows
    # or collects statistics. The actual operation has no business grants.
    admin("ALTER TABLE public.shapes SET (autovacuum_enabled=false);")
    origin = pin()
    run("unknown", origin)
    run("legacy", None)
    admin("""
        INSERT INTO public.shapes(shape_id) SELECT generate_series(2,2607);
        ANALYZE public.shapes;
    """)
    run("analyzed", origin)
    admin("INSERT INTO public.shapes(shape_id) SELECT generate_series(2608,5200);")
    # The same estimates prove the reader did not calculate an exact live count.
    run("stale", origin)
    for case, grant in [("column", "SELECT (shape_id) ON public.shapes"),
                        ("other", "SELECT (other) ON public.second_table"),
                        ("write", "UPDATE (hidden) ON public.shapes")]:
        admin(f"GRANT {grant} TO shape_reader;")
        run(case, origin)
        admin(f"REVOKE {grant} FROM shape_reader;")
    admin("CREATE ROLE stats_peer; GRANT stats_peer TO shape_reader;")
    run("member", origin)
    admin("REVOKE stats_peer FROM shape_reader; DROP ROLE stats_peer;")
    for case, key in [("wrong_db", "databaseOid"), ("wrong_schema", "namespaceOid"),
                      ("wrong_oid", "relationOid"), ("wrong_node", "fileNode")]:
        run(case, {**origin, key: origin[key] + 1000000})
    admin("ALTER TABLE public.shapes ENABLE ROW LEVEL SECURITY;")
    run("rls", origin)
    admin("ALTER TABLE public.shapes DISABLE ROW LEVEL SECURITY;")
    admin("CREATE TABLE public.child_shapes () INHERITS(public.shapes);")
    run("inherits", origin)
    admin("DROP TABLE public.child_shapes;")
    # Keep the same name and OID but replace the physical heap.
    admin("VACUUM FULL public.shapes;")
    rewritten = pin()
    if origin["relationOid"] != rewritten["relationOid"] or origin["fileNode"] == rewritten["fileNode"]:
        raise RuntimeError("expected a physical rewrite of the original heap")
    run("rewrite", origin)
    admin("DELETE FROM public.shapes WHERE shape_id>2607; ANALYZE public.shapes;")
    run("repin", rewritten)
    admin("""
        ALTER TABLE public.shapes RENAME TO old_shapes;
        CREATE TABLE public.shapes (LIKE public.old_shapes) WITH (autovacuum_enabled=false);
    """)
    new = pin()
    if new["relationOid"] == rewritten["relationOid"]:
        raise RuntimeError("expected a new table under the original name")
    run("replaced", rewritten)
    run("new", new)
