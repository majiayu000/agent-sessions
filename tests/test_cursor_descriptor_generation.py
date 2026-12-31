"""Exercise the Cursor generator CLI on synthetic bundle text; no installed CLI required."""
from pathlib import Path
import os
import re
import subprocess
import sys
import tempfile
import unittest


GEN = Path(__file__).resolve().parents[1] / "scripts" / "cursor-agent-descriptor" / "gen_descriptor.py"
ROOTS = ("ConversationStateStructure", "ConversationTurnStructure", "UserMessage",
         "ConversationStep", "ShellCommand", "ShellOutput")


def fixture_class(symbol, name, fields="", ref="", package=True):
    prefix = 'static $p(){return"agent.v1."}' if package else ""
    return f'class {symbol} extends Base{{{prefix}static $(){{return["{name}{fields}"{ref}]}}}}'


def previous_descriptor(package="google.protobuf", tag="old", omit=None):
    messages = "".join(f'  message_type {{\n    name: "{name}"\n'
                       f'    field {{\n      name: "{tag}"\n      number: 1\n'
                       '      label: LABEL_OPTIONAL\n      type: TYPE_STRING\n    }\n  }\n'
                       for name in ("Value", "Struct", "ListValue") if name != omit)
    enum = (f'  enum_type {{\n    name: "NullValue"\n    value {{\n'
            f'      name: "{tag.upper()}"\n      number: 0\n    }}\n  }}\n'
            if omit != "NullValue" else "")
    filename = package.replace(".", "_") + ".proto"
    return (f'file {{\n  name: "{filename}"\n  package: "{package}"\n'
            + messages + enum + '  syntax: "proto3"\n}\n')


def generate(reference, extra="", old=None, modules=""):
    root = fixture_class("Root", ROOTS[0], "|1 entry #0", "," + reference)
    others = "".join(fixture_class(f"R{i}", name) for i, name in enumerate(ROOTS[1:]))
    bundle = '{"fixture.js"(t,e,r){' + root + others + extra + '}'
    bundle += ("," + modules if modules else "") + '}'
    # The generator copies these declarations from the preceding descriptor.
    if old is None:
        old = previous_descriptor()
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        (directory / "fixture.js").write_text(bundle, encoding="utf-8")
        (directory / "old.txt").write_text(old, encoding="utf-8")
        return subprocess.run([sys.executable, "-I", str(GEN), tmp, str(directory / "old.txt")],
                              capture_output=True, text=True, check=False)


class GenerationTests(unittest.TestCase):
    def test_imports_resolve_only_through_the_target_export_table(self):
        dep = ('"dependency.js"(t,e,r){"use strict";r.d(e,{Public:()=>Private,State:()=>Hidden});'
               + fixture_class("Private", "Detail")
               + 'var Hidden=(0,c.QT)(c.r,"agent.v1.","Status",[[0,"UNKNOWN"]]);}')
        for key, name in (("Public", "Detail"), ("State", "Status")):
            with self.subTest(exported=key):
                run = generate("dep." + key, 'var dep=r("dependency.js");', modules=dep)
                self.assertEqual(run.returncode, 0, run.stderr)
                self.assertIn('type_name: ".agent.v1.' + name + '"', run.stdout)
        for key in ("Private", "Hidden", "Absent"):
            with self.subTest(not_exported=key):
                run = generate("dep." + key, 'var dep=r("dependency.js");', modules=dep)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("agent.v1.ConversationStateStructure dep." + key, run.stderr)
                self.assertEqual(run.stdout, "")

    def test_well_known_types_come_from_their_own_package(self):
        extra = fixture_class("Entry", "Detail")
        expected = generate("Entry", extra)
        self.assertEqual(expected.returncode, 0, expected.stderr)
        foreign = previous_descriptor("aiserver.v1", "foreign")
        for old in (foreign + previous_descriptor(), previous_descriptor() + foreign):
            with self.subTest(foreign_first=old.startswith(foreign)):
                run = generate("Entry", extra, old=old)
                self.assertEqual(run.returncode, 0, run.stderr)
                self.assertEqual(run.stdout, expected.stdout)

    def test_foreign_symbols_cannot_replace_missing_well_known_types(self):
        foreign = previous_descriptor("aiserver.v1", "foreign")
        for missing in ("Value", "Struct", "ListValue", "NullValue"):
            with self.subTest(missing=missing):
                old = foreign + previous_descriptor(omit=missing)
                run = generate("Entry", fixture_class("Entry", "Detail"), old=old)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("missing google.protobuf." + missing, run.stderr)
                self.assertEqual(run.stdout, "")

    def test_unresolved_reachable_reference_fails_without_descriptor(self):
        for extra in ("", fixture_class("Missing", "Entry", package=False)):
            with self.subTest(extra=extra):
                run = generate("Missing", extra)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("agent.v1.ConversationStateStructure Missing", run.stderr)
                self.assertEqual(run.stdout, "")

    def test_nested_message_pulls_in_its_enclosing_messages_and_their_fields(self):
        # No root refers to Outer or Middle directly. The generator still needs
        # their declarations to attach Leaf at its fully qualified type name.
        extra = (fixture_class("Leaf", "Outer.Middle.Leaf")
                 + fixture_class("Mid", "Outer.Middle")
                 + fixture_class("Outer", "Outer", "|1 sibling #0", ",Sibling")
                 + fixture_class("Sibling", "Sibling"))
        run = generate("Leaf", extra)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn('type_name: ".agent.v1.Outer.Middle.Leaf"', run.stdout)
        self.assertRegex(run.stdout, r'(?s)  message_type \{\n    name: "Outer".*?'
                         r'    nested_type \{\n      name: "Middle"\n'
                         r'      nested_type \{\n        name: "Leaf"')
        self.assertIn('type_name: ".agent.v1.Sibling"', run.stdout)
        self.assertIn('  message_type {\n    name: "Sibling"', run.stdout)

    def test_nested_enum_pulls_in_its_enclosing_message(self):
        extra = (fixture_class("Outer", "Outer")
                 + 'var Status=(0,c.QT)(c.r,"agent.v1.","Outer.Status",[[0,"UNKNOWN"]]);')
        run = generate("Status", extra)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn('type_name: ".agent.v1.Outer.Status"', run.stdout)
        self.assertIn('  message_type {\n    name: "Outer"\n'
                      '    enum_type {\n      name: "Status"', run.stdout)

    def test_bundle_directory_is_literal_even_with_a_matching_sibling(self):
        expected = generate("Entry", fixture_class("Entry", "Selected"))
        self.assertEqual(expected.returncode, 0, expected.stderr)
        with tempfile.TemporaryDirectory() as tmp:
            old = Path(tmp) / "old.txt"
            old.write_text(previous_descriptor(), encoding="utf-8")
            for name, entry in (("build[1]", "Selected"), ("build1", "Sibling")):
                directory = Path(tmp) / name
                directory.mkdir()
                root = fixture_class("Root", ROOTS[0], "|1 entry #0", ",Entry")
                others = "".join(fixture_class(f"R{i}", n) for i, n in enumerate(ROOTS[1:]))
                body = root + others + fixture_class("Entry", entry)
                (directory / "fixture.js").write_text('{"fixture.js"(t,e,r){' + body + '}}',
                                                       encoding="utf-8")
                with self.subTest(sibling_present=entry == "Sibling"):
                    run = subprocess.run([sys.executable, "-I", str(GEN), "build[1]", str(old)],
                                         cwd=tmp, capture_output=True, text=True, check=False)
                    self.assertEqual(run.returncode, 0, run.stderr)
                    self.assertEqual(run.stdout, expected.stdout)

    @unittest.skipUnless(os.name == "posix", "requires POSIX directory permissions")
    def test_literal_path_does_not_require_listing_its_parent(self):
        with tempfile.TemporaryDirectory() as tmp:
            parent = Path(tmp) / "bundles"
            bundle = parent / "build[1]"
            bundle.mkdir(parents=True)
            classes = "".join(fixture_class(f"R{i}", n) for i, n in enumerate(ROOTS))
            (bundle / "fixture.js").write_text('{"fixture.js"(t,e,r){' + classes + '}}',
                                               encoding="utf-8")
            old = Path(tmp) / "old.txt"
            old.write_text(previous_descriptor(), encoding="utf-8")
            try:
                parent.chmod(0o100)
                if os.access(parent, os.R_OK):
                    self.skipTest("parent can still be listed")
                run = subprocess.run([sys.executable, "-I", str(GEN), str(bundle), str(old)],
                                     capture_output=True, text=True, check=False)
            finally:
                parent.chmod(0o700)
            self.assertEqual(run.returncode, 0, run.stderr)
            self.assertIn('name: "ConversationStateStructure"', run.stdout)

    def test_missing_enclosing_message_fails_without_descriptor(self):
        run = generate("Leaf", fixture_class("Leaf", "Absent.Leaf"))
        self.assertNotEqual(run.returncode, 0)
        self.assertIn("agent.v1.Absent", run.stderr)
        self.assertIn("agent.v1.Absent.Leaf", run.stderr)
        self.assertEqual(run.stdout, "")

    def test_optional_fields_follow_real_oneofs_in_descriptor_order(self):
        fields = "|1 early 9?|2 left 9 action|3 right 9 action|4 late 9?|5 count 5 choice"
        run = generate("Entry", fixture_class("Entry", "Detail", fields))
        self.assertEqual(run.returncode, 0, run.stderr)
        groups = re.findall(r'    oneof_decl \{\n      name: "([^"]+)"\n    \}', run.stdout)
        self.assertEqual(groups, ["action", "choice", "_early", "_late"])
        fields = re.findall(r'    field \{\n(.*?)\n    \}', run.stdout, re.S)
        members = []
        for field in fields:
            index = re.search(r'oneof_index: (\d+)', field)
            if index:
                name = re.search(r'name: "([^"]+)"', field).group(1)
                members.append((name, groups[int(index.group(1))], "proto3_optional: true" in field))
        self.assertEqual(members, [("early", "_early", True), ("left", "action", False),
                                   ("right", "action", False), ("late", "_late", True),
                                   ("count", "choice", False)])

    def test_optional_group_names_do_not_collide_with_real_oneofs_or_fields(self):
        # The optional field occurs before both the real group and the other
        # field that occupy its first two candidate names.
        fields = "|1 item 9?|2 branch 9 _item|3 X_item 9|4 _meta 9?|5 fine 5?"
        run = generate("Entry", fixture_class("Entry", "Detail", fields))
        self.assertEqual(run.returncode, 0, run.stderr)
        groups = re.findall(r'    oneof_decl \{\n      name: "([^"]+)"\n    \}', run.stdout)
        self.assertEqual(groups, ["_item", "XX_item", "X_meta", "_fine"])
        members = re.findall(r'    field \{\n      name: "([^"]+)"\n[^}]*?oneof_index: (\d+)',
                             run.stdout)
        self.assertEqual([(name, groups[int(index)]) for name, index in members],
                         [("item", "XX_item"), ("branch", "_item"),
                          ("_meta", "X_meta"), ("fine", "_fine")])

    def test_resolved_reference_emits_complete_descriptor(self):
        run = generate("Entry", fixture_class("Entry", "Detail"))
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn('type_name: ".agent.v1.Detail"', run.stdout)
        self.assertIn('name: "Detail"', run.stdout)
        self.assertNotIn("UNRESOLVED", run.stdout)


if __name__ == "__main__":
    unittest.main()
