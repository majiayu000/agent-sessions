"""Exercise the Cursor generator CLI on synthetic bundle text; no installed CLI required."""
from pathlib import Path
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


def generate(reference, extra=""):
    root = fixture_class("Root", ROOTS[0], "|1 entry #0", "," + reference)
    others = "".join(fixture_class(f"R{i}", name) for i, name in enumerate(ROOTS[1:]))
    bundle = '{"fixture.js"(t,e,r){' + root + others + extra + '}}'
    # The generator copies these declarations from the preceding descriptor.
    old = ('file {\n  name: "google_protobuf.proto"\n  package: "google.protobuf"\n'
           + "".join(f'  message_type {{\n    name: "{name}"\n  }}\n'
                     for name in ("Value", "Struct", "ListValue"))
           + '  enum_type {\n    name: "NullValue"\n    value {\n'
             '      name: "NULL_VALUE"\n      number: 0\n    }\n  }\n}\n')
    with tempfile.TemporaryDirectory() as tmp:
        directory = Path(tmp)
        (directory / "fixture.js").write_text(bundle, encoding="utf-8")
        (directory / "old.txt").write_text(old, encoding="utf-8")
        return subprocess.run([sys.executable, "-I", str(GEN), tmp, str(directory / "old.txt")],
                              capture_output=True, text=True, check=False)


class GenerationTests(unittest.TestCase):
    def test_unresolved_reachable_reference_fails_without_descriptor(self):
        for extra in ("", fixture_class("Missing", "Entry", package=False)):
            with self.subTest(extra=extra):
                run = generate("Missing", extra)
                self.assertNotEqual(run.returncode, 0)
                self.assertIn("agent.v1.ConversationStateStructure Missing", run.stderr)
                self.assertEqual(run.stdout, "")

    def test_resolved_reference_emits_complete_descriptor(self):
        run = generate("Entry", fixture_class("Entry", "Detail"))
        self.assertEqual(run.returncode, 0, run.stderr)
        self.assertIn('type_name: ".agent.v1.Detail"', run.stdout)
        self.assertIn('name: "Detail"', run.stdout)
        self.assertNotIn("UNRESOLVED", run.stdout)


if __name__ == "__main__":
    unittest.main()
