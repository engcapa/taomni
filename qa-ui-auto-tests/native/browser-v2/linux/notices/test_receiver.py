"""Synthetic loader and Debian ownership checks, without executing an input binary."""
from pathlib import Path
import unittest

from notices import receiver


TABLE = """
 0x0000000000000001 (NEEDED)            Shared library: [libc.so.6]
 0x000000000000000e (SONAME)            Library soname: [liblocal.so.4]
"""


class Receiver(unittest.TestCase):
    def test_system_imports_have_one_matching_soname_and_no_alternate_lookup(self):
        self.assertEqual(receiver.imports(TABLE, "liblocal.so.4"), ["libc.so.6"])
        self.assertEqual(receiver.imports(TABLE.splitlines()[-1], "liblocal.so.4"), [])
        for text in (
            TABLE.replace("liblocal.so.4", "libother.so"), TABLE + TABLE,
            TABLE.replace("libc.so.6", "/lib/libc.so.6"), TABLE.splitlines()[1],
            TABLE.replace("libc.so.6", "libcef.so"),
            TABLE + "\n(RPATH) [alternate]", TABLE + "\n(RUNPATH) [/usr/local/lib]",
            TABLE + "\n(NEEDED) [libc.so.6]", TABLE + "\n(NEEDED) unparsed",
            TABLE + "\n(AUDIT) [module.so]", TABLE + "\n(FILTER) [wrapper.so]",
        ):
            with self.subTest(text=text), self.assertRaises(ValueError):
                receiver.imports(text, "liblocal.so.4")

    def test_walk_shared_edges_and_cycles_once(self):
        deps = {"liba.so": ["libb.so", "libc.so"], "libb.so": ["liba.so"],
                "libc.so": ["libb.so"]}
        calls = []

        def inspect(name):
            calls.append(name)
            return {"needed": deps[name], "target": name}

        files = receiver.closure(["liba.so", "libb.so"], inspect)
        self.assertEqual(sorted(calls), sorted(deps))
        self.assertEqual({n: x["needed"] for n, x in files.items()}, deps)
        with self.assertRaises(ValueError):
            receiver.closure([], inspect)
        with self.assertRaises(ValueError):
            receiver.closure(["liba.so", "libb.so"], lambda n: {"needed": [], "target": "libfoo.so"})

    def test_each_canonical_path_has_one_debian_owner(self):
        targets = [Path("/usr/lib/libone.so.2"), Path("/usr/lib/libtwo.so.2.4")]
        good = "libone2:amd64: /usr/lib/libone.so.2\nlibtwo2:amd64: /usr/lib/libtwo.so.2.4\n"
        self.assertEqual(receiver.owners(targets, good), dict(zip(targets, ["libone2:amd64", "libtwo2:amd64"])))
        for bad in (
            good + good, good.splitlines()[0], good.replace("libone", "libthree"),
            good.replace(":amd64", ":arm64"), good.replace("libone2", "libone2, libalt"),
            good + "diversion by abc: /usr/lib/other.so\n",
        ):
            with self.subTest(text=bad), self.assertRaises(ValueError):
                receiver.owners(targets, bad)

    def test_binary_and_source_package_versions_stay_distinct(self):
        good = "libfoo2:amd64\tfoo\t1:2.1-7\t1:2.1-7+b1\tamd64\tinstalled\n"
        result = receiver.metadata({"libfoo2:amd64"}, good)
        self.assertEqual(result["libfoo2:amd64"], {
            "source": "foo", "version": "1:2.1-7+b1", "sourceVersion": "1:2.1-7", "arch": "amd64",
        })
        for bad in (
            good + good, "", good.replace("libfoo2", "libother2"),
            good.replace("installed", "unpacked"), good.replace("\tamd64", "\ti386"),
            good.replace("\tfoo\t", "\t\t"), good.replace("1:2.1-7+b1", ""),
        ):
            with self.subTest(text=bad), self.assertRaises(ValueError):
                receiver.metadata({"libfoo2:amd64"}, bad)

    def test_abi_symbols_and_dependencies_match_the_current_inventory(self):
        from notices.bom import ABI_GROUP, ROOT_REF
        from runtime_image import IMAGES

        dependency = {"ref": ROOT_REF, "dependsOn": []}
        library = {"bom-ref": "abi/libone.so", "name": "libone.so", "group": ABI_GROUP}
        links = [{"ref": "runtime/" + name, "dependsOn": ["abi/libone.so"]} for name in IMAGES]
        original = {"metadata": {"component": {"bom-ref": ROOT_REF}},
                    "components": [library], "dependencies": [dependency, *links]}
        self.assertEqual(receiver.requirements(original), (["libone.so"], links))
        for invalid in (
            dict(original, components=[library, library]), dict(original, components=[]),
            dict(original, components=[dict(library, name="libother.so")]),
            dict(original, dependencies=[dependency, *links[1:]]),
            dict(original, dependencies=[dependency, *links, links[0]]),
            dict(original, metadata={"component": {"bom-ref": "old"}}),
        ):
            with self.assertRaises(ValueError):
                receiver.requirements(invalid)
