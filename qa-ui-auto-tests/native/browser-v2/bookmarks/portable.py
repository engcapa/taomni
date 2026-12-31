"""Only the two original, non-secret TC-BV2-SESSION-002 exports are admissible."""

import csv
from datetime import datetime, timezone
import io
import json

CASE = "TC-BV2-SESSION-002"
NAME = "BV2 portable bookmark"
URL = "https://example.test/manual/" + "chapter-1234567890/" * 27 + "end?view=full#last"
JSON_NAME = "bv2-session.taomni-sessions.json"
CSV_NAME = "bv2-session.csv"
HEADER = (
    "name,session_type,host,port,username,auth_method,private_key_path,password,"
    "group_path,description,tags,startup_cmd,jump_host,jump_port,jump_user,"
    "jump_key_path,compression,x11,agent_forward"
).split(",")


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def unique(pairs):
    result = dict(pairs)
    require(len(result) == len(pairs), "Duplicate JSON key")
    return result


def document(raw):
    return json.loads(raw.decode("utf-8"), object_pairs_hook=unique)


def validate_json(raw):
    obj = document(raw)
    stamp = obj["exported_at"]
    require(len(stamp) <= 32 and datetime.fromisoformat(stamp).tzinfo == timezone.utc,
            "Invalid export timestamp")
    expected = {
        "format": "taomni.sessions",
        "schema_version": 1,
        "exported_at": stamp,
        "security": {"secrets": "excluded", "includes_private_key_paths": True},
        "scope": {"folder_path": None},
        "sessions": [{
            "name": NAME, "type": "Browser", "folder_path": None, "host": URL, "port": 0,
            "username": None, "auth": {"kind": "none"},
            "options": {"disableAiWrite": False}, "sort_order": 0,
        }],
    }
    require(json.dumps(obj, sort_keys=True) == json.dumps(expected, sort_keys=True),
            "Expected one synthetic JSON bookmark")


def validate_csv(raw):
    rows = list(csv.reader(io.StringIO(raw.decode("utf-8"), newline=""), strict=True))
    fields = [NAME, "Browser", URL, "0", "", "none"]
    expected = fields + [""] * (len(HEADER) - len(fields))
    require(rows == [HEADER, expected], "Expected one synthetic CSV bookmark")
