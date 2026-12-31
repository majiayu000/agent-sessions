"""Synthetic regressions for the documented Antigravity export entry point."""
import errno
import importlib.util
import io
import json
import os
from pathlib import Path
import stat
import sys
import tempfile
import unittest
from unittest.mock import patch


SOURCE = Path(__file__).resolve().parents[1] / "examples" / "export_antigravity.py"
SPEC = importlib.util.spec_from_file_location("export_antigravity", SOURCE)
exporter = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(exporter)

RESULT = {"trajectory": {"cascadeId": "fixture", "steps": [{"text": "合成"}]}, "numTotalSteps": 1}


class ExportCompletenessTests(unittest.TestCase):
    def export_reply(self, output, steps, total, **identity):
        # Exercise discovery, RPC decoding and publication without contacting a
        # process or server. The first two RPCs are the probe and load calls.
        process = ("10 /Applications/Antigravity.app/Contents/Resources/bin/"
                   "language_server --csrf_token=fixture")
        listener = exporter.subprocess.CompletedProcess([], 0, stdout="127.0.0.1:1234 (LISTEN)")
        reply = {"trajectory": {"steps": steps, **identity}, "numTotalSteps": total}
        responses = [io.BytesIO(b"{}"), io.BytesIO(b"{}"), io.BytesIO(json.dumps(reply).encode())]
        with patch.object(exporter.subprocess, "check_output", return_value=process), \
             patch.object(exporter.subprocess, "run", return_value=listener), \
             patch.object(exporter.urllib.request, "urlopen", side_effect=responses), \
             patch.object(sys, "argv", [str(SOURCE), "fixture", str(output)]), \
             patch.object(sys, "stdout", new_callable=io.StringIO) as stdout:
            exporter.main()
            return json.loads(stdout.getvalue())

    def test_null_optional_submessages_match_omission_without_losing_steps(self):
        cases = [
            ({"metadata": None}, {}),
            ({"metadata": {"modelUsage": None, "createdAt": "now"}},
             {"metadata": {"createdAt": "now"}}),
            ({"userInput": None}, {}),
        ]
        for explicit, absent in cases:
            with self.subTest(explicit=explicit), tempfile.TemporaryDirectory() as tmp:
                paths = [Path(tmp) / name for name in ("explicit.json", "absent.json")]
                for path, fields in zip(paths, (explicit, absent)):
                    steps = [{"plannerResponse": {"text": "keep"}, **fields},
                             {"userInput": {"userConfig": {}, "activeUserState": {}, "text": "next"},
                              "metadata": {"modelUsage": {"responseHeader": {}, "count": 2}}}]
                    self.assertEqual(self.export_reply(path, steps, 2), {"steps": 2, "exported": True})
                self.assertEqual(paths[0].read_bytes(), paths[1].read_bytes())
                rows = json.loads(paths[0].read_bytes())["trajectory"]["steps"]
                self.assertEqual(rows[0]["plannerResponse"], {"text": "keep"})
                self.assertEqual(rows[0]["metadata"], absent.get("metadata", {}))
                self.assertEqual(rows[1], {"userInput": {"text": "next"},
                                           "metadata": {"modelUsage": {"count": 2}}})

    def test_malformed_submessages_and_non_object_steps_never_publish(self):
        for bad in (False, [], ""):
            for step in (bad, {"metadata": bad}, {"metadata": {"modelUsage": bad}},
                         {"userInput": bad}):
                with self.subTest(step=step), tempfile.TemporaryDirectory() as tmp:
                    output = Path(tmp) / "out.json"
                    with self.assertRaises(ValueError):
                        self.export_reply(output, [step], 1)
                    self.assertEqual(list(output.parent.iterdir()), [])

    def test_conflicting_or_malformed_conversation_id_never_publishes(self):
        for cascade_id in ("other-conversation", "", None, 1):
            with self.subTest(cascade_id=cascade_id), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / "out.json"
                with self.assertRaises(ValueError):
                    self.export_reply(output, [{}], 1, cascadeId=cascade_id)
                self.assertEqual(list(output.parent.iterdir()), [])

    def test_matching_or_omitted_conversation_id_exports_requested_id(self):
        for identity in ({"cascadeId": "fixture"}, {}):
            with self.subTest(identity=identity), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / "out.json"
                self.assertEqual(self.export_reply(output, [{}], 1, **identity),
                                 {"steps": 1, "exported": True})
                self.assertEqual(json.loads(output.read_bytes())["trajectory"]["cascadeId"],
                                 "fixture")

    def test_invalid_step_counts_never_publish(self):
        for total, size in ((True, 1), (False, 0), (1.9, 1), (-0.5, 0),
                            (" 1", 1), ("1_0", 10), (None, 0), (2, 1)):
            with self.subTest(total=total), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / "out.json"
                with self.assertRaises(ValueError):
                    self.export_reply(output, [{}] * size, total)
                self.assertFalse(output.exists())

    def test_empty_non_array_steps_never_publish(self):
        for steps in ({}, ""):
            with self.subTest(steps=steps), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / "out.json"
                with self.assertRaises(ValueError):
                    self.export_reply(output, steps, 0)
                self.assertFalse(output.exists())

    def test_integer_and_decimal_string_totals_publish_complete_arrays(self):
        for total, steps in ((0, []), (1, [{}]), ("0", []), ("1", [{}])):
            with self.subTest(total=total), tempfile.TemporaryDirectory() as tmp:
                output = Path(tmp) / "out.json"
                report = self.export_reply(output, steps, total)
                self.assertEqual(report, {"steps": len(steps), "exported": True})
                data = json.loads(output.read_bytes())
                self.assertEqual(data["numTotalSteps"], len(steps))
                self.assertEqual(len(data["trajectory"]["steps"]), len(steps))


class ExportPublicationTests(unittest.TestCase):
    def export_to(self, output):
        # Exercise the CLI from argument parsing through its success report. No
        # native app, process enumeration or network service is involved.
        with patch.object(exporter, "export", return_value=RESULT) as request, \
             patch.object(sys, "argv", [str(SOURCE), "fixture", str(output)]), \
             patch.object(sys, "stdout", new_callable=io.StringIO) as stdout:
            exporter.main()
            request.assert_called_once_with("fixture")
            self.assertEqual(json.loads(stdout.getvalue()), {"steps": 1, "exported": True})

    def test_interrupted_write_leaves_destination_absent_and_retry_succeeds(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "export.json"
            fdopen = os.fdopen

            def failing_writer(fd, *args, **kwargs):
                file = fdopen(fd, *args, **kwargs)
                write = file.write

                def fail_after_prefix(data):
                    write(data[:8])
                    file.flush()
                    raise OSError(errno.ENOSPC, "synthetic full volume")

                file.write = fail_after_prefix
                return file

            with patch.object(os, "fdopen", failing_writer):
                with self.assertRaises(OSError) as error:
                    self.export_to(output)
            self.assertEqual(error.exception.errno, errno.ENOSPC)
            self.assertEqual(list(output.parent.iterdir()), [])

            self.export_to(output)
            self.assertEqual(json.loads(output.read_bytes()), RESULT)
            if os.name == "posix":
                self.assertEqual(stat.S_IMODE(output.stat().st_mode), 0o600)
            self.assertEqual(list(output.parent.iterdir()), [output])

    def test_existing_output_is_rejected_before_native_discovery(self):
        # SOURCE already exists. Do not load a trajectory merely to reject its destination.
        with patch.object(exporter, "export", side_effect=RuntimeError("native app offline")) as request, \
             patch.object(sys, "argv", [str(SOURCE), "fixture", str(SOURCE)]):
            with self.assertRaises(FileExistsError):
                exporter.main()
        request.assert_not_called()

    def test_existing_output_is_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "export.json"
            output.write_bytes(b"previous export")
            with self.assertRaises(FileExistsError):
                self.export_to(output)
            self.assertEqual(output.read_bytes(), b"previous export")
            self.assertEqual(list(output.parent.iterdir()), [output])

    def test_competing_writer_keeps_its_output(self):
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory) / "export.json"
            link = os.link

            def concurrent_link(staging, destination):
                self.assertFalse(output.exists())
                self.assertEqual(json.loads(Path(staging).read_bytes()), RESULT)
                output.write_bytes(b"concurrent export")
                return link(staging, destination)

            with patch.object(os, "link", concurrent_link):
                with self.assertRaises(FileExistsError):
                    self.export_to(output)
            self.assertEqual(output.read_bytes(), b"concurrent export")
            self.assertEqual(list(output.parent.iterdir()), [output])


if __name__ == "__main__":
    unittest.main()
