from contextlib import redirect_stdout
from io import StringIO
import json
import os
from pathlib import Path
import plistlib
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from release import build
from setup_reporter import SOURCE
from upload import apple_files, run, sentry


CONFIG = {"SENTRY_ORG": "example", "SENTRY_PROJECT": "checkout", "SENTRY_AUTH_TOKEN": "fixture"}


class UploadTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name)
        self.work = self.root / "private"

    def test_apple_paths_come_from_each_bundles_executable(self):
        app = self.root / "Sample.app"
        dsym = self.root / "Archive.dSYM"
        for mac in (False, True):
            base = app / "Contents" if mac else app
            base.mkdir()
            info = base / "Info.plist"
            info.write_bytes(plistlib.dumps({"CFBundleExecutable": "Store"}, fmt=plistlib.FMT_BINARY))
            bytecode, binary, symbols = apple_files(app, dsym)
            self.assertEqual(binary, base / ("MacOS/Store" if mac else "Store"))
            self.assertEqual(bytecode, base / ("Resources/app.ibc" if mac else "app.ibc"))
            self.assertEqual(symbols, dsym / "Contents/Resources/DWARF/Store")
            info.write_bytes(plistlib.dumps({"CFBundleExecutable": "../private"}))
            with self.assertRaisesRegex(ValueError, "executable"):
                apple_files(app, dsym)

    def test_token_is_only_passed_to_the_requested_upload(self):
        with patch.dict(os.environ, CONFIG), patch("upload.subprocess.run") as execute:
            execute.return_value.stdout = b"{}"
            sentry(self.root, "sourcemaps", "resolve", self.work)
            self.assertNotIn("SENTRY_AUTH_TOKEN", execute.call_args.kwargs["env"])
            sentry(self.root, "sourcemaps", "upload", self.work, credentials=CONFIG)
            self.assertEqual(execute.call_args.kwargs["env"]["SENTRY_AUTH_TOKEN"], "fixture")
            self.assertNotIn("fixture", execute.call_args.args[0])
        with patch.dict(os.environ, {}, clear=True), self.assertRaisesRegex(ValueError, "SENTRY_AUTH_TOKEN"):
            run(self.work, upload=True)

    def test_web_upload_requires_verified_inputs_and_explicit_opt_in(self):
        build("web", SOURCE, self.work)
        asset, = (self.work / "upload").glob("*.mjs")
        debug_id = json.loads(asset.with_suffix(".mjs.map").read_bytes())["debug_id"]
        report = {"total": 1, "resolved": 1, "withDebugId": 1,
                  "files": [{"path": asset.name, "debugId": debug_id}]}
        receipt = {"org": "example", "project": "checkout", "filesUploaded": 1}
        with patch.dict(os.environ, CONFIG), patch("upload.sentry") as cli, redirect_stdout(StringIO()):
            cli.side_effect = [report, report, receipt]
            run(self.work)
            self.assertEqual(cli.call_count, 1)
            self.assertEqual(cli.call_args.args[1:3], ("sourcemaps", "resolve"))
            run(self.work, upload=True)
            self.assertEqual(cli.call_count, 3)
            self.assertEqual(cli.call_args.args[1:5], ("sourcemaps", "upload", "--no-rewrite", "--wait"))
            self.assertEqual(cli.call_args.kwargs["credentials"], CONFIG)
            self.assertFalse(cli.call_args.args[-1].exists())
            (self.work / "upload/unrelated.mjs").write_text("private")
            with self.assertRaisesRegex(ValueError, "reviewed"):
                run(self.work, upload=True)
            self.assertEqual(cli.call_count, 3)

    def test_failed_map_check_prevents_all_native_uploads(self):
        with patch.dict(os.environ, CONFIG), patch("upload.android", return_value=[["native"]]), \
                patch("upload.verify_maps", side_effect=ValueError("bad map")), patch("upload.sentry") as cli:
            with self.assertRaisesRegex(ValueError, "bad map"):
                run(self.work, play=self.root / "play", upload=True)
            cli.assert_not_called()
