"""GitHub Linux only. Helpers selected by redis-session.py after isolated TLS setup.
The Worker never receives the fixture writer's key or its Redis password.
"""
import json
import os
import secrets
import subprocess


KEY = "public_scores:builds"
TEST = "orchestration_native_redis_scores_one_exact_read_and_one_original_alias_claim"
ROWS = [
    ("linux_fast", "cedar", -2147483648),
    ("mac_stable", "alder", 0),
    ("win_preview", "elm", 2147483647),
    ("seat", "oak", -1),
    ("desk", "birch", 2),
    ("chair", "ash", -3),
    ("board", "maple", 4),
    ("shelf", "pine", 5),
]
CASES = (
    "one", "valid", "eight", "denied", "broader_acl", "sibling_acl",
    "missing", "partial", "wrong_type", "fractional", "overflow", "underflow",
)


def credentials():
    return {role: secrets.token_hex(32) for role in (
        "score_setup", "score_reader", "broad_score_reader", "sibling_score_reader"
    )}


def roles(logins):
    grants = "-@all +acl|whoami +acl|dryrun +info +zmscore"
    return "\n".join([
        f"user score_setup on >{logins['score_setup']} resetkeys ~{KEY} -@all +zadd +zrange +set +del +type +get",
        f"user score_reader on >{logins['score_reader']} resetkeys %R~{KEY} {grants}",
        f"user broad_score_reader on >{logins['broad_score_reader']} resetkeys %R~{KEY} {grants} +zrange",
        f"user sibling_score_reader on >{logins['sibling_score_reader']} resetkeys %R~{KEY} %R~{KEY}:* {grants}",
    ])


def snapshot(setup):
    kind = setup("TYPE", KEY)
    if kind == "none":
        return (kind, "")
    if kind == "string":
        return (kind, setup("GET", KEY))
    if kind == "zset":
        return (kind, setup("ZRANGE", KEY, "0", "-1", "WITHSCORES"))
    raise RuntimeError("unexpected score fixture type")


def prepare(setup, case):
    if setup("DEL", KEY) not in ["0", "1"]:
        raise RuntimeError("unable to reset disposable score key")
    if case == "wrong_type":
        if setup("SET", KEY, "wrong-type") != "OK":
            raise RuntimeError("cannot seed string")
    elif case != "missing":
        values = {name: str(score) for name, _, score in ROWS}
        values["not_selected"] = "1.25"
        if case == "partial":
            del values["mac_stable"]
        invalid = {"fractional": "-0.5", "overflow": "2147483648", "underflow": "-2147483649"}
        if case in invalid:
            values["mac_stable"] = invalid[case]
        payload = [token for name, value in values.items() for token in (value, name)]
        if setup("ZADD", KEY, *payload) != str(len(values)):
            raise RuntimeError("cannot prepare sorted set")
        result = snapshot(setup)
        lines = result[1].splitlines()
        if len(lines) != 2 * len(values) or dict(zip(lines[::2], lines[1::2])) != values:
            raise RuntimeError("unexpected initial score values")
        return result
    return snapshot(setup)


def check_scores(root, env, cli, base, pin, logins, command_stats):
    if (os.environ.get("GITHUB_ACTIONS") != "true" or os.environ.get("RUNNER_OS") != "Linux"
            or os.getuid() == 0 or base["host"] != "127.0.0.1" or not 1024 < base["port"] <= 65535):
        raise RuntimeError("requires disposable Linux hosted loopback fixture")

    def setup(*cmd):
        return cli(*cmd, score_role="score_setup")

    for cmd in [("ZADD", KEY, "1", "denied"), ("ZSCORE", KEY, "linux_fast"),
                ("ZRANGE", KEY, "0", "-1"), ("ZSCAN", KEY, "0"), ("TYPE", KEY),
                ("ZMSCORE", KEY + ":child", "linux_fast"), ("ZMSCORE", "public_scores:other", "linux_fast")]:
        if "NOPERM" not in cli(*cmd, score_role="score_reader"):
            raise RuntimeError("isolated score ACL does not deny broader commands")
    for case in CASES:
        baseline = prepare(setup, case)
        role = {"broader_acl": "broad_score_reader", "sibling_acl": "sibling_score_reader"}.get(case, "score_reader")
        entries = ROWS[:{"one": 1, "eight": 8}.get(case, 3)]
        members = [dict(name=name, alias=alias) for name, alias, _ in entries]
        target = dict(base, id="build_metrics", classification="public", principal=role, redis=dict(
            pin, keys=["public_scores:other" if case == "denied" else KEY], projection="publicScores",
            publicScores=dict(allScoresPublic=True, members=members)))
        test_env = {**env, "TAOMNI_QA_SCORE_CASE": case, "TAOMNI_QA_REDIS_PORT": str(base["port"]),
                    "TAOMNI_QA_REDIS_PASSWORD": logins[role],
                    "TAOMNI_ORCH_REDIS_CA_PEM": (root / "ca.crt").read_text(encoding="ascii"),
                    "TAOMNI_ORCH_DATABASE_CATALOG": json.dumps([target])}
        before = command_stats(cli)
        test = "orchestration::worker_sessions::tests::hosted::redis_score_hosted::" + TEST
        subprocess.run(["cargo", "test", "--locked", "--lib", test,
                        "--", "--exact", "--ignored", "--test-threads=1", "--show-output"],
                       env=test_env, check=True, timeout=240)
        after = command_stats(cli)
        reads = 2 if case in ("one", "valid", "eight") else int(case not in ("denied", "broader_acl", "sibling_acl"))
        if after.get("zmscore", 0) - before.get("zmscore", 0) != reads:
            raise RuntimeError("unexpected number of score reads")
        for cmd, count in after.items():
            if cmd not in {"zmscore", "auth", "info", "acl|whoami", "acl|dryrun"} and count != before.get(cmd, 0):
                raise RuntimeError("other commands executed in the isolated score interval")
        if snapshot(setup) != baseline:
            raise RuntimeError("a selected or hidden member was changed")
        print(f"Verified public scores case {case} executed {reads} ZMSCORE", flush=True)
