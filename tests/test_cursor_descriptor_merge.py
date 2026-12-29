"""Synthetic CLI regressions for the Cursor descriptor merge helper."""
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest


MERGE = Path(__file__).resolve().parents[1] / "scripts" / "cursor-agent-descriptor" / "merge.py"


def field(name, number, kind="TYPE_STRING", oneof_index=None, optional=False):
    oneof = "" if oneof_index is None else f"oneof_index: {oneof_index}\n"
    presence = "proto3_optional: true\n" if optional else ""
    return (f'field {{\nname: "{name}"\nnumber: {number}\n'
            f'label: LABEL_OPTIONAL\ntype: {kind}\n{oneof}{presence}}}\n')


def choices(entry_group, declarations=("left", "right")):
    # Each group has a permanent member, including when entry is independent.
    fields = [("entry", 1, entry_group), ("left_value", 2, "left"), ("right_value", 3, "right")]
    body = "".join(field(name, number) for name, number, group in fields if group is None)
    for index, choice in enumerate(declarations):
        body += "".join(field(name, number, oneof_index=index)
                        for name, number, group in fields if group == choice)
    return body + "".join(f'oneof_decl {{\nname: "{choice}"\n}}\n' for choice in declarations)


def descriptor(body):
    return ('file {\nname: "fixture.proto"\npackage: "fixture"\nmessage_type {\n'
            f'name: "Record"\n{body}}}\nsyntax: "proto3"\n}}\n')


class MergeDescriptorTests(unittest.TestCase):
    def merge(self, old, new):
        return self.merge_files(descriptor(old), descriptor(new))

    def merge_files(self, old, new):
        with tempfile.TemporaryDirectory() as tmp:
            old_path, new_path = Path(tmp) / "old.txt", Path(tmp) / "new.txt"
            old_path.write_text(old, encoding="utf-8")
            new_path.write_text(new, encoding="utf-8")
            return subprocess.run([sys.executable, "-I", str(MERGE), str(old_path), str(new_path)],
                                  capture_output=True, text=True, check=False)

    def test_unbalanced_input_never_publishes_a_partial_descriptor(self):
        valid = descriptor(field("current", 1))
        # Extra top-level close between two complete files used to hide the tail.
        trailing = valid.replace("fixture", "another")
        # Truncation after a whole scalar line used to look like closed blocks.
        malformed = [
            (valid + "}\n" + trailing, "unexpected closing brace",
             len(valid.splitlines()) + 1),
            (valid[:valid.rindex("}")], "unclosed block", 1),
            (valid[:valid.index('}\n')], "unclosed block", 6),
        ]
        for broken, diagnostic, line in malformed:
            for source in ("old", "new"):
                with self.subTest(source=source, diagnostic=diagnostic, line=line):
                    run = self.merge_files(broken if source == "old" else valid,
                                           broken if source == "new" else valid)
                    self.assertNotEqual(run.returncode, 0)
                    self.assertEqual(run.stdout, "")
                    self.assertIn(source + " descriptor: " + diagnostic, run.stderr)
                    self.assertIn(f"line {line}", run.stderr)

    def test_consecutive_complete_file_blocks_keep_the_second_file(self):
        first = descriptor(field("current", 1))
        second = descriptor(field("tail", 2)).replace("fixture", "another")
        run = self.merge_files(first + second, first + second)
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn('name: "another.proto"', run.stdout)
        self.assertIn('name: "tail"', run.stdout)

    def test_restore_all_fields_to_retained_empty_message(self):
        fields = field("legacy", 7) + field("count", 9, "TYPE_UINT32")
        merged = self.merge(fields, "")
        self.assertEqual(merged.returncode, 0, merged.stderr)
        # Merging identical descriptors provides the canonical formatting.
        unchanged = self.merge(fields, fields)
        self.assertEqual(unchanged.returncode, 0, unchanged.stderr)
        self.assertEqual(merged.stdout, unchanged.stdout)
        self.assertIn('name: "legacy"', merged.stdout)
        self.assertIn('name: "count"', merged.stdout)

    def test_restore_last_field_to_empty_nested_message(self):
        def nested(body):
            return f'nested_type {{\nname: "Child"\n{body}}}\n'

        old = field("current", 1) + nested(field("previous", 2))
        new = field("current", 1) + nested("")
        merged = self.merge(old, new)
        self.assertEqual(merged.returncode, 0, merged.stderr)
        unchanged = self.merge(old, old)
        self.assertEqual(unchanged.returncode, 0, unchanged.stderr)
        self.assertEqual(merged.stdout, unchanged.stdout)
        self.assertIn('name: "previous"', merged.stdout)

    def test_moving_existing_field_into_or_out_of_oneof_aborts(self):
        for before, after in ((None, "left"), ("left", None)):
            with self.subTest(before=before, after=after):
                merged = self.merge(choices(before), choices(after))
                self.assertNotEqual(merged.returncode, 0)
                self.assertIn("field conflict fixture.Record 1", merged.stderr)
                self.assertEqual(merged.stdout, "")

    def test_moving_existing_field_between_oneofs_at_same_index_aborts(self):
        merged = self.merge(choices("left"), choices("right", ("right", "left")))
        self.assertNotEqual(merged.returncode, 0)
        self.assertIn("field conflict fixture.Record 1", merged.stderr)
        self.assertEqual(merged.stdout, "")

    def test_optional_group_spelling_can_change_when_real_group_is_added_or_removed(self):
        old = (field("key", 1, oneof_index=0, optional=True)
               + 'oneof_decl {\nname: "_key"\n}\n')
        both = (field("key", 1, oneof_index=1, optional=True)
                + field("branch", 2, oneof_index=0)
                + 'oneof_decl {\nname: "_key"\n}\noneof_decl {\nname: "X_key"\n}\n')
        expected = self.merge(both, both)
        self.assertEqual(expected.returncode, 0, expected.stderr)
        for before, after in ((old, both), (both, old)):
            with self.subTest(real_group_added=after == both):
                result = self.merge(before, after)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout, expected.stdout)

    def test_removed_optional_is_not_restored_into_a_real_oneof_with_its_old_name(self):
        old = (field("key", 1, oneof_index=0, optional=True)
               + 'oneof_decl {\nname: "_key"\n}\n')
        new = field("branch", 2, oneof_index=0) + 'oneof_decl {\nname: "_key"\n}\n'
        for before, after in ((old, new), (new, old)):
            with self.subTest(optional_restored=before == old):
                result = self.merge(before, after)
                self.assertEqual(result.returncode, 0, result.stderr)
                groups = re.findall(r'    oneof_decl \{\n      name: "([^"]+)"\n    \}', result.stdout)
                self.assertEqual(groups, ["_key", "X_key"])
                fields = re.findall(r'    field \{\n      name: "([^"]+)"\n[^}]*?oneof_index: (\d+)',
                                    result.stdout)
                self.assertEqual({name: groups[int(i)] for name, i in fields},
                                 {"branch": "_key", "key": "X_key"})

    def test_reordering_declarations_with_stable_membership_succeeds(self):
        reordered = choices("left", ("right", "left"))
        merged = self.merge(choices("left"), reordered)
        unchanged = self.merge(reordered, reordered)
        self.assertEqual(merged.returncode, 0, merged.stderr)
        self.assertEqual(unchanged.returncode, 0, unchanged.stderr)
        self.assertEqual(merged.stdout, unchanged.stdout)

    def test_restored_field_stays_with_surviving_oneof_members(self):
        declarations = ('oneof_decl {\nname: "first"\n}\n'
                        'oneof_decl {\nname: "second"\n}\n')
        first = field("kept", 1, oneof_index=0)
        gone = field("old_member", 2, oneof_index=0)
        second = field("other", 3, oneof_index=1)
        old = first + gone + second + declarations
        merged = self.merge(old, first + second + declarations)
        unchanged = self.merge(old, old)
        self.assertEqual(merged.returncode, 0, merged.stderr)
        self.assertEqual(unchanged.returncode, 0, unchanged.stderr)
        self.assertEqual(merged.stdout, unchanged.stdout)

    def test_restored_real_oneof_precedes_optional_groups_and_preserves_members(self):
        def declarations(*names):
            return "".join(f'oneof_decl {{\nname: "{name}"\n}}\n' for name in names)

        old = (field("left", 4, oneof_index=0) + field("right", 5, oneof_index=0)
               + field("previous", 6, oneof_index=1, optional=True)
               + declarations("removed", "_previous"))
        new = (field("present", 1, oneof_index=0) + field("flag", 2, oneof_index=1, optional=True)
               + field("count", 3, oneof_index=2, optional=True)
               + declarations("kept", "_flag", "_count"))
        merged = self.merge(old, new)
        self.assertEqual(merged.returncode, 0, merged.stderr)
        groups = re.findall(r'    oneof_decl \{\n      name: "([^"]+)"\n    \}', merged.stdout)
        self.assertEqual(groups, ["kept", "removed", "_flag", "_count", "_previous"])
        fields = re.findall(r'    field \{\n      name: "([^"]+)"\n[^}]*?oneof_index: (\d+)', merged.stdout)
        self.assertEqual([(name, groups[int(i)]) for name, i in fields],
                         [("present", "kept"), ("flag", "_flag"), ("count", "_count"),
                          ("left", "removed"), ("right", "removed"), ("previous", "_previous")])

    def test_renumbered_field_aborts_instead_of_restoring_duplicate_name(self):
        merged = self.merge(field("entry", 4), field("entry", 8))
        self.assertNotEqual(merged.returncode, 0)
        self.assertIn("field name conflict fixture.Record.entry: 4 -> 8", merged.stderr)
        self.assertEqual(merged.stdout, "")

    def test_renumbered_enum_value_aborts_instead_of_restoring_duplicate_name(self):
        def status(number):
            return ('enum_type {\nname: "Status"\n'
                    'value {\nname: "UNSPECIFIED"\nnumber: 0\n}\n'
                    f'value {{\nname: "READY"\nnumber: {number}\n}}\n}}\n')

        merged = self.merge(status(1), status(2))
        self.assertNotEqual(merged.returncode, 0)
        self.assertIn("enum name conflict fixture.Record.Status.READY: 1 -> 2", merged.stderr)
        self.assertEqual(merged.stdout, "")

    def test_type_kind_changes_abort_before_publishing(self):
        enum = ('enum_type {\nname: "Payload"\nvalue {\nname: "UNSPECIFIED"\n'
                'number: 0\n}\n}\n')
        for nested in (False, True):
            key = "nested_type" if nested else "message_type"
            message = f'{key} {{\nname: "Payload"\n}}\n'
            wrap = (descriptor if nested else
                    lambda body: 'file {\nname: "fixture.proto"\npackage: "fixture"\n'
                    + body + 'syntax: "proto3"\n}\n')
            path = "fixture.Record.Payload" if nested else "fixture.Payload"
            for before, after, before_kind, after_kind in (
                    (message, enum, key, "enum_type"), (enum, message, "enum_type", key)):
                with self.subTest(path=path, before=before_kind, after=after_kind):
                    merged = self.merge_files(wrap(before), wrap(after))
                    self.assertNotEqual(merged.returncode, 0)
                    self.assertEqual(merged.stdout, "")
                    self.assertIn(f"type kind conflict {path}: {before_kind} -> {after_kind}",
                                  merged.stderr)

    def test_same_short_name_in_different_scopes_is_not_a_conflict(self):
        nested = 'nested_type {\nname: "Payload"\n}\n'
        outer_enum = ('enum_type {\nname: "Payload"\nvalue {\nname: "UNSPECIFIED"\n'
                      'number: 0\n}\n}\n')
        new = descriptor("").replace('syntax: "proto3"', outer_enum + 'syntax: "proto3"')
        merged = self.merge_files(descriptor(nested), new)
        self.assertEqual(merged.returncode, 0, merged.stderr)
        self.assertIn('    nested_type {\n      name: "Payload"', merged.stdout)
        self.assertIn('  enum_type {\n    name: "Payload"', merged.stdout)

    def test_independent_new_field_and_removed_field_still_coexist(self):
        merged = self.merge(field("legacy", 4), field("current", 8))
        self.assertEqual(merged.returncode, 0, merged.stderr)
        self.assertIn('name: "current"', merged.stdout)
        self.assertIn('name: "legacy"', merged.stdout)

    def test_reused_number_with_changed_type_still_aborts(self):
        merged = self.merge(field("entry", 1), field("entry", 1, "TYPE_BYTES"))
        self.assertNotEqual(merged.returncode, 0)
        self.assertIn("field conflict fixture.Record 1", merged.stderr)
        self.assertEqual(merged.stdout, "")


if __name__ == "__main__":
    unittest.main()
