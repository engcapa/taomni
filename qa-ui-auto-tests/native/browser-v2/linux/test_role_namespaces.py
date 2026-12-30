"""Do not count a common private namespace as service-level separation."""
import unittest

from control import admit
from control_review import review
from role_namespaces import Membership
from test_control_admission import pending
from test_control_review import complete


def row(sample, role):
    return next(record for record in sample["roles"] if record["role"] == role)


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
            for name in ("user", "net"):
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
