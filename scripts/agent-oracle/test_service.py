"""Offline protocol/decision tests. No driver, database, socket or host access."""
from copy import deepcopy
from datetime import datetime
from hashlib import sha256
import json
from types import SimpleNamespace
import unittest
from unittest.mock import patch, Mock, MagicMock

import catalog
import service

ID = "ad5b5e32-ebb9-47c8-8c68-cccf75a609cb"
SECOND = "f2b936c5-a6c1-43f7-916f-65c701a083ba"
PASSWORD = "synthetic-db-only"
TOKEN = "a" * 64
PEM = b"BEGIN CERTIFICATE (not a usable key)"


def profile():
    row = dict(targetRef="f" * 64, host="catalog.or.test", principal="or_reader",
               database="sandbox", schema="geometry", table="shapes", columns=["shape_id", "name"],
               oracle=dict(release="19.26.0.0.0", serviceId="0a1519b0-f3d3-489b-adc9-de71744bdeda",
                           rootSha256="b" * 64, certificateSha256="c" * 64, sessionPort=2484,
                           databaseRootSha256=sha256(PEM).hexdigest(),
                           tokenSha256=sha256(TOKEN.encode()).hexdigest(),
                           dbUniqueName="vaultdb", instanceName="qa1", pdbName="pdbdemo",
                           userId=122, ownerId=123, objectId=41679046, dataObjectId=41679047,
                           createdAt="2026-01-02 03:04:05", lastDdlAt="2026-01-02 03:05:06",
                           columns=[dict(dataType="number", maxBytes=22, precision=9, nullable=False),
                                    dict(dataType="varchar2", maxBytes=48, precision=0, nullable=True)]))
    return catalog.parse(json.dumps(row), PEM)


def environment():
    row = profile()
    data = dict(SERVER_PROTOCOL="HTTP/1.1", HTTP_HOST="catalog.or.test:9443", SCRIPT_NAME="",
                PATH_INFO=service.PATH, QUERY_STRING="", REQUEST_METHOD="POST", CONTENT_LENGTH="0",
                HTTP_ACCEPT=service.MIME, HTTP_CACHE_CONTROL="no-store",
                HTTP_X_TAOMNI_SERVICE=row["oracle"]["serviceId"], HTTP_X_TAOMNI_OPERATION=ID,
                HTTP_X_TAOMNI_TARGET=row["targetRef"], HTTP_AUTHORIZATION="Bearer " + TOKEN)
    data.update({"wsgi.url_scheme": "https", "wsgi.multiprocess": False, "wsgi.multithread": True})
    return data


class Store:
    def __init__(self):
        self.config = SimpleNamespace(row=profile(), pem=PEM, password=PASSWORD)
        self.used = set()
        self.valid = True

    def verify(self):
        catalog.require(self.valid)

    def reserve(self, operation):
        catalog.require(operation not in self.used)
        self.used.add(operation)


def call(handler, **changes):
    status = []
    data = handler({**environment(), **changes}, lambda s, h: status.append(s))
    return status[0], b"".join(data)


class Checks(unittest.TestCase):
    def test_registration_validation_and_strict_public_data_classes(self):
        for key, value in [("objectId", True), ("columns", []), ("userId", 123),
                           ("databaseRootSha256", "0" * 64), ("release", "19.12.0.0.0"),
                           ("sessionPort", 1521), ("unexpected", "secret")]:
            row = profile()
            row["oracle"][key] = value
            with self.assertRaises(catalog.Refused):
                catalog.parse(json.dumps(row), PEM)
        with self.assertRaises(catalog.Refused):
            catalog.parse(json.dumps(profile()).replace("{", '{"host":"evil",', 1), PEM)

    def test_headers_and_scope_are_checked_before_claim_or_login(self):
        endpoint = service.Endpoint(None, Store())
        with patch("service.observe") as read:
            for key, value in [
                ("HTTP_AUTHORIZATION", "Basic ignored"), ("HTTP_AUTHORIZATION", "Bearer " + "b"*64),
                ("HTTP_X_TAOMNI_SERVICE", SECOND), ("HTTP_X_TAOMNI_OPERATION", ID.upper()),
                ("HTTP_X_TAOMNI_TARGET", "1"*64), ("HTTP_CONNECTION", "upgrade"),
                ("HTTP_TRANSFER_ENCODING", "chunked"), ("HTTP_X_FORWARDED_HOST", "evil"),
                ("HTTP_COOKIE", "value"), ("HTTP_HOST", "host"), ("PATH_INFO", service.PATH + "/"),
                ("wsgi.multithread", False), ("wsgi.multiprocess", True), ("wsgi.url_scheme", "http"),
                ("CONTENT_LENGTH", "1"), ("REQUEST_METHOD", "GET"), ("QUERY_STRING", "sql=test"),
            ]:
                self.assertEqual(call(endpoint, **{key: value}), ("403 Forbidden", b""), key)
            read.assert_not_called()
            self.assertEqual(endpoint.registry.used, set())

    def test_once_per_id_with_or_without_a_response(self):
        for failure in [True, False]:
            ledger = Store()
            with patch("service.observe") as read:
                if failure:
                    read.side_effect = RuntimeError(PASSWORD)
                status, body = call(service.Endpoint(None, ledger))
                self.assertNotIn(PASSWORD.encode(), body)
                self.assertNotIn(TOKEN.encode(), body)
                if failure:
                    self.assertEqual((status, body), ("503 Service Unavailable", b""))
                else:
                    self.assertEqual(status, "200 OK")
                    self.assertEqual(json.loads(body)["operationId"], ID)
                self.assertEqual(call(service.Endpoint(None, ledger)), ("403 Forbidden", b""))
                read.assert_called_once()

    def test_early_delete_tombstones_the_id_and_never_cancels_another_login(self):
        endpoint = service.Endpoint(None, Store())
        current = service.Job(SECOND)
        endpoint.active = current
        current.attach(Mock())
        self.assertEqual(call(endpoint, REQUEST_METHOD="DELETE"), ("204 No Content", b""))
        current.active.cancel.assert_not_called()
        self.assertEqual(call(endpoint, REQUEST_METHOD="DELETE", HTTP_X_TAOMNI_OPERATION=SECOND),
                         ("204 No Content", b""))
        current.active.cancel.assert_called_once_with()
        with self.assertRaises(catalog.Refused):
            current.check()
        endpoint.active = None
        with patch("service.observe") as read:
            self.assertEqual(call(endpoint), ("403 Forbidden", b""))
            read.assert_not_called()

    def test_late_success_after_cancellation_or_rotation_cannot_publish(self):
        for failure in ("cancel", "rotate"):
            endpoint = service.Endpoint(None, Store())
            def interrupt(*_args):
                if failure == "rotate":
                    endpoint.registry.valid = False
                else:
                    call(endpoint, REQUEST_METHOD="DELETE")
            with patch("service.observe", side_effect=interrupt):
                self.assertEqual(call(endpoint), ("403 Forbidden", b""))
            self.assertIsNone(endpoint.active)

    def test_closed_distinct_snapshots_and_rollback_after_failed_read(self):
        row = profile()
        for reason in ("success", "first", "second", "rollback", "close"):
            driver = SimpleNamespace(__version__=catalog.VERSION, is_thin_mode=Mock(), connect=Mock())
            driver.is_thin_mode.return_value = True
            login = MagicMock(thin=True)
            driver.connect.return_value = login
            cursor = login.cursor.return_value.__enter__.return_value
            actions = []
            def execute(statement):
                actions.append(statement)
            def inspect(*_):
                actions.append("observe")
                if reason in ("first", "second") and actions.count("observe") == (1 if reason == "first" else 2):
                    raise catalog.Refused()
            def rollback():
                actions.append("rollback")
                catalog.require(reason != "rollback")
            def close():
                actions.append("close")
                catalog.require(reason != "close")
            cursor.execute.side_effect = execute
            login.rollback.side_effect = rollback
            login.close.side_effect = close
            with patch("catalog.ssl.SSLContext") as make_context, patch("catalog.inspect", side_effect=inspect):
                context = make_context.return_value
                context.verify_mode = catalog.ssl.CERT_REQUIRED
                context.check_hostname = True
                def run():
                    catalog.observe(driver, service.Job(ID), row, PEM, PASSWORD)
                if reason == "success":
                    run()
                else:
                    with self.assertRaises(catalog.Refused):
                        run()
            repeats = 1 if reason in ("first", "rollback") else 2
            self.assertEqual(actions, ["SET TRANSACTION READ ONLY", "observe", "rollback"] * repeats + ["close"])
            options = driver.connect.call_args.kwargs
            self.assertEqual((options["host"], options["port"], options["protocol"]),
                             ("127.0.0.1", 2484, "tcps"))
            self.assertEqual(options["ssl_server_cert_dn"], "CN=catalog.or.test")
            self.assertTrue(options["ssl_server_dn_match"])
            self.assertEqual(options["retry_count"], 0)
            self.assertFalse(login.autocommit)
            self.assertLessEqual(login.call_timeout, 1500)

    def test_exact_privileges_identity_and_complete_physical_order(self):
        row = profile()
        answers = dict(catalog.PRIVILEGES)
        answers.update({
            catalog.IDENTITY: [("OR_READER", "OR_READER", "OR_READER", "122", "PASSWORD",
                                "sandbox", "VAULTDB", "qa1", "PDBDEMO", "tcps", "127.0.0.1", None, "FALSE", "LOCAL")],
            catalog.VERSION_SQL: [("19.26.0.0.0",)],
            catalog.USER_IDS: [("OR_READER", 122), ("GEOMETRY", 123)],
            catalog.READ_PRIV: [("GEOMETRY", "SHAPES", "GEOMETRY", "READ", "NO", "NO", "NO", "TABLE")],
            catalog.OTHER_GRANT: [], catalog.COL_GRANT: [],
            catalog.OBJECT: [(41679046, 41679047, datetime(2026, 1, 2, 3, 4, 5),
                              datetime(2026, 1, 2, 3, 5, 6))],
            catalog.TABLE: [("YES", "N", "NO", "NO", "NO", "N", None, None, "VALID")],
            catalog.COLUMNS: [(1, 1, 1, "SHAPE_ID", "NUMBER", 22, 9, 0, None, "N", "NO", "NO", "YES", "NO", None),
                              (2, 2, 2, "NAME", "VARCHAR2", 48, None, None, "B", "Y", "NO", "NO", "YES", "NO", None)],
        })
        cursor = Mock()
        cursor.fetchmany.side_effect = lambda limit: reply[cursor.execute.call_args.args[0]][:limit]
        reply = deepcopy(answers)
        catalog.inspect(cursor, service.Job(ID), row)
        for sql, expected in answers.items():
            reply = deepcopy(answers)
            reply[sql].append(("unexpected",))
            with self.assertRaises(catalog.Refused):
                catalog.inspect(cursor, service.Job(ID), row)
            if not expected:
                continue
            for position in range(len(expected[0])):
                reply = deepcopy(answers)
                record = list(reply[sql][0])
                record[position] = "different"
                reply[sql][0] = tuple(record)
                with self.assertRaises(catalog.Refused):
                    catalog.inspect(cursor, service.Job(ID), row)


if __name__ == "__main__":
    unittest.main()
