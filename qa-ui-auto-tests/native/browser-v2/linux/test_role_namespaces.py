"""Do not count a common private namespace as service-level separation."""
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from control import admit
from control_review import review
from role_namespaces import Membership, identity_scope, single_mapping
from test_control_admission import pending
from test_control_review import complete


def row(sample, role):
    return next(record for record in sample["roles"] if record["role"] == role)


class UserIdentities(unittest.TestCase):
    def test_one_non_root_mapping_in_both_directions(self):
        self.assertTrue(single_mapping(b"       3010       3010          1\n", 3010))
        self.assertFalse(single_mapping(b"0 0 1\n", 0))
        for data in (b"0 3010 1\n", b"3010 0 1\n", b"3010 3010 2\n",
                     b"3010 3010 1\n3100 3100 1\n", b"3010 3010 1", b"03010 3010 1\n",
                     b"3010 3010 1\n" + b" " * 128):
            with self.subTest(data=data):
                self.assertFalse(single_mapping(data, 3010))

    def test_both_maps_and_group_changes_are_checked_without_exporting_ids(self):
        with TemporaryDirectory() as name, patch.object(os, "getuid", return_value=3001), \
                patch.object(os, "getgid", return_value=3002):
            entry = Path(name)
            self.assertEqual(identity_scope(entry, False), "controller")
            self.assertEqual(identity_scope(entry, True), "unreadable")
            expected = {"uid_map": b"3001 3001 1\n", "gid_map": b"3002 3002 1\n", "setgroups": b"deny\n"}
            for key, value in expected.items():
                (entry / key).write_bytes(value)
            self.assertEqual(identity_scope(entry, True), "single")
            for key, bad in (("uid_map", b"0 3001 1\n"), ("gid_map", b"3001 3001 1\n"),
                             ("setgroups", b"allow\n")):
                (entry / key).write_bytes(bad)
                self.assertEqual(identity_scope(entry, True), "different")
                (entry / key).write_bytes(expected[key])

    def test_a_good_last_observation_cannot_replace_a_missing_or_root_map(self):
        for role in ("network", "gpu-process", "renderer", "zygote", "browser"):
            for label in ("different", "unreadable", None, True):
                for make in (pending, complete):
                    result = make(True)
                    subject = row(result["samples"][1], role)
                    if label is None:
                        del subject["identityScope"]
                    else:
                        subject["identityScope"] = label
                    with self.subTest(role=role, label=label, make=make):
                        if make is pending:
                            self.assertFalse(admit(result))
                        else:
                            self.assertIn(role + ":identity-map", review(result))


class ServiceNamespaces(unittest.TestCase):
    def test_controller_is_zero_and_each_type_has_stable_local_labels(self):
        controller = {"pid": 230015, "user": 380040, "net": 470031}
        first = dict(controller, user=390012, net=480012)
        second = dict(first, net=490003)
        observed = Membership()
        self.assertEqual(observed.describe(controller, controller)["namespaceGroups"],
                         {"pid": 0, "user": 0, "net": 0})
        a = observed.describe(first, controller)
        self.assertEqual(a, {"privatePid": False, "privateUser": True, "privateNet": True,
                             "namespaceGroups": {"pid": 0, "user": 1, "net": 1}})
        self.assertEqual(observed.describe(second, controller)["namespaceGroups"],
                         {"pid": 0, "user": 1, "net": 2})
        self.assertEqual(observed.describe(first, controller), a)

    def test_churn_aliases_and_missing_evidence_prevent_the_send_and_replay(self):
        for host in (True, False):
            for name in ("user", "net", "pid"):
                for problem in ("alias", "changed", "missing", "zero", "boolean"):
                    for make in (pending, complete):
                        result = make(host)
                        for index, sample in enumerate(result["samples"]):
                            groups = row(sample, "network")["namespaceGroups"]
                            if problem == "alias":
                                groups[name] = row(sample, "gpu-process")["namespaceGroups"][name]
                            elif problem == "missing":
                                del groups[name]
                            elif problem == "changed":
                                if index == 1:
                                    groups[name] += 100
                            else:
                                groups[name] = 0 if problem == "zero" else True
                        with self.subTest(name=name, host=host, problem=problem, make=make):
                            if make is pending:
                                self.assertFalse(admit(result))
                            else:
                                reason = {"alias": "network:shared-" + name,
                                          "changed": "changed-namespace"}.get(problem, "invalid-namespace-groups")
                                self.assertIn(reason, review(result))

    def test_private_network_and_user_do_not_make_a_pid_namespace(self):
        result = pending(True)
        for sample in result["samples"]:
            gpu = row(sample, "gpu-process")
            gpu["namespaceGroups"]["pid"] = 0
            gpu["privatePid"] = False
        self.assertFalse(admit(result))
