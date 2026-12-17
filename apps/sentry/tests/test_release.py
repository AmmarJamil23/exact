import json
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory
import unittest
from uuid import UUID

from release import build, stage_app, web_asset
from setup_reporter import MODULE, SOURCE


class ReleaseTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name).resolve()
        self.app = self.root / "project"
        self.build = self.root / "build"
        self.android = MODULE / "android"
        (self.app / self.android).mkdir(parents=True)
        for path in ["app.contract", "build-id.ts", self.android / "Mapping.kt"]:
            shutil.copyfile(SOURCE / path, self.app / path)

    def test_independent_ids_only_in_build_copy(self):
        (self.app / ".env.local").write_text("private")
        (self.app / ".sentryclirc").write_text("private")
        (self.app / "node_modules").mkdir()
        alias = self.app / "alias"
        alias.symlink_to("app.contract")
        first = stage_app(self.app, self.build, android=True)
        second = stage_app(self.app, self.root / "update", android=False)
        mapping = (self.build / "mapping.uuid").read_text().strip()
        self.assertEqual(UUID(mapping).version, 4)
        self.assertIn(mapping, (first / self.android / "Mapping.kt").read_text())
        self.assertNotIn(mapping, (second / self.android / "Mapping.kt").read_text())
        self.assertNotEqual((first / "build-id.ts").read_text(), (second / "build-id.ts").read_text())
        self.assertTrue((first / "node_modules").samefile(self.app / "node_modules"))
        self.assertTrue((first / "alias").samefile(first / "app.contract"))
        self.assertFalse((first / ".env.local").exists())
        self.assertFalse((first / ".sentryclirc").exists())
        self.assertEqual(self.build.stat().st_mode & 0o077, 0)
        for path in ["build-id.ts", self.android / "Mapping.kt"]:
            self.assertEqual((SOURCE / path).read_bytes(), (self.app / path).read_bytes())
        with self.assertRaises(FileExistsError):
            stage_app(self.app, self.build, android=True)

    def test_no_build_in_app_or_over_a_custom_identifier(self):
        with self.assertRaisesRegex(ValueError, "outside"):
            stage_app(self.app, self.app / "private", android=True)
        (self.app / "build-id.ts").write_text("custom")
        with self.assertRaisesRegex(ValueError, "placeholder"):
            stage_app(self.app, self.build, android=False)
        self.assertFalse(self.build.exists())

    def test_escaped_source_link_is_refused(self):
        (self.app / "other").symlink_to("..")
        with self.assertRaisesRegex(ValueError, "outside"):
            stage_app(self.app, self.build, android=True)

    def test_link_that_escapes_only_after_relocation_is_refused(self):
        (self.app / "other").symlink_to("../project/app.contract")
        with self.assertRaisesRegex(ValueError, "changes target"):
            stage_app(self.app, self.build, android=False)

    def test_web_release_has_one_private_map_and_only_the_id_is_published(self):
        build("web", SOURCE, self.build)
        asset = web_asset(self.build)
        identifier = (self.build / "app/build-id.ts").read_text().split("'")[1]
        self.assertEqual(UUID(identifier).version, 4)
        self.assertIn(identifier, asset.read_text())
        self.assertFalse(list((self.build / "dist").rglob("*.map")))
        # the static server requires a matching build record adjacent to the publication.
        script = 'import {staticPublication} from "./web/serve/serve.mjs"; staticPublication(process.argv[1]);'
        subprocess.run(["bun", "-e", script, self.build / "dist"], cwd=SOURCE.parents[1], check=True)
        report = json.loads((self.build / "dist.json").read_bytes())
        record = report["result"]["app_source_maps"]["assets/" + asset.name]
        self.assertNotIn("sourcesContent", record["map"])
        private_map = json.loads((self.build / "upload" / (asset.name + ".map")).read_bytes())
        self.assertEqual(private_map["debug_id"], identifier)
        self.assertNotIn("sourcesContent", private_map)
        asset.with_name("app.000000000000.mjs").touch()
        with self.assertRaisesRegex(ValueError, "exactly one"):
            web_asset(self.build)
