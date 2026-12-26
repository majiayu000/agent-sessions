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
