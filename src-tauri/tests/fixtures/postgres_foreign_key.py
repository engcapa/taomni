"""Additional isolated PostgreSQL suite, imported only by postgres-session.py."""
import json
import subprocess


def check(tool, root, port, client, original, test_env, restricted):
    def admin(sql):
        return tool("psql", "-X", "-qAt", "-h", root, "-p", port, "-U", "postgres", "-d", "geometry",
                    "-v", "ON_ERROR_STOP=1", input=sql, capture_output=True, text=True).stdout

    def replace(delete="RESTRICT", suffix=""):
        if delete not in ("RESTRICT", "SET NULL") or suffix not in ("", "NOT VALID"):
            raise ValueError("unexpected fixture state")
        admin(f"""
            ALTER TABLE public.shapes DROP CONSTRAINT IF EXISTS shapes_palette_fk;
            ALTER TABLE public.shapes ADD CONSTRAINT shapes_palette_fk
                FOREIGN KEY (shape_id, name) REFERENCES public.palettes (external_id, label)
                MATCH FULL ON UPDATE CASCADE ON DELETE {delete} DEFERRABLE INITIALLY IMMEDIATE {suffix};
        """)

    def pin():
        raw = admin("""
            SELECT k.conrelid::bigint,k.confrelid::bigint,k.oid::bigint
            FROM pg_catalog.pg_constraint k
            WHERE k.conrelid='public.shapes'::regclass AND k.confrelid='public.palettes'::regclass
              AND k.conname='shapes_palette_fk' AND k.contype='f';
        """)
        source, target, constraint = [int(x) for x in raw.strip().split("|")]
        if min(source, target, constraint) < 16384 or len({source, target, constraint}) != 3:
            raise RuntimeError("invalid fixture object identity")
        return dict(name="shapes_palette_fk", table="palettes", columns=["external_id", "label"],
                    sourceOid=source, targetOid=target, constraintOid=constraint)

    def run(case, relation):
        scope = original if relation is None else {**original, "foreignKey": relation}
        selected = {**test_env, "TAOMNI_QA_PG_FOREIGN_CASE": case,
                    "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([scope])}
        subprocess.run(["cargo", "test", "--locked", "--lib",
                        "orchestration_native_postgres_foreign_key_requires_both_tables_order_and_original_oids",
                        "--", "--ignored", "--show-output", "--test-threads=1"],
                       env=selected, check=True, timeout=180)
        print(f"Checked PostgreSQL foreign key {case}", flush=True)

    admin("""
        CREATE TABLE public.palettes (external_id integer, label text, hidden text, PRIMARY KEY(external_id, label));
        INSERT INTO public.palettes VALUES(1, 'unreleased-name', 'other-unreleased-hidden');
        GRANT SELECT (external_id, label) ON public.palettes TO shape_reader;
    """)
    replace()
    for denied in ["SELECT hidden FROM public.palettes",
                   "BEGIN; DELETE FROM public.palettes; ROLLBACK;",
                   "BEGIN; UPDATE public.shapes SET name=NULL; ROLLBACK;"]:
        attempt = subprocess.run(restricted + [denied], env=client, text=True, capture_output=True)
        if not attempt.returncode or "42501" not in attempt.stderr:
            raise RuntimeError("unexpected additional role privilege")
    print("PostgreSQL foreign key restricted role denied extra reads and writes (42501)", flush=True)
    initial = pin()
    run("accept", initial)
    run("legacy", None)
    run("reverse", {**initial, "columns": ["label", "external_id"]})
    run("oid", {**initial, "targetOid": initial["targetOid"] + 1000000})
    for case, grant in [("extra", "SELECT (other) ON public.second_table"),
                        ("hidden", "SELECT (hidden) ON public.palettes")]:
        admin(f"GRANT {grant} TO shape_reader;")
        run(case, initial)
        admin(f"REVOKE {grant} FROM shape_reader;")
    admin("REVOKE SELECT (label) ON public.palettes FROM shape_reader;")
    run("missing", initial)
    admin("GRANT SELECT (label) ON public.palettes TO shape_reader;")
    replace()
    if pin()["constraintOid"] == initial["constraintOid"]:
        raise RuntimeError("replacement constraint was not independent")
    run("stale", initial)
    replace(suffix="NOT VALID")
    run("unvalidated", pin())
    replace(delete="SET NULL")
    run("set_null", pin())
    replace()
    run("new", pin())
