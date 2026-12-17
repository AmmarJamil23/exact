import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch

from setup_reporter import MODULE, PACKAGE, setup


class SetupTest(unittest.TestCase):
    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.app = Path(temp.name).resolve()
        self.manifest = self.app / "app.json"
        self.module = self.app / MODULE
        self.manifest.write_text('{"name":"Shop","packages":["local/meter"]}')
        self.manifest.chmod(0o640)
        (self.app / "app.contract").write_text('component App:\n  view:\n    text "Shop"\n')
        (self.app / "app.ts").write_text("export function read() { return true; }")
        (self.app / "package.json").write_text('{"scripts":{"postinstall":"exit 1"}}')
        (self.app / "modules/meter").mkdir(parents=True)
        (self.app / "modules/meter/module.contract").write_text("module:\n  async read() -> string\n")

    def snapshot(self):
        def content(path):
            if path.is_symlink():
                return os.readlink(path)
            return path.read_bytes() if path.is_file() else None

        return {p.relative_to(self.app): content(p) for p in self.app.rglob("*")}

    def test_existing_app_keeps_its_sources_packages_and_settings(self):
        original = self.snapshot()
        setup(self.app)
        result = self.snapshot()
        self.assertEqual(json.loads(self.manifest.read_bytes()), {"name": "Shop", "packages": ["local/meter", PACKAGE]})
        self.assertEqual(self.manifest.stat().st_mode & 0o777, 0o640)
        for path, data in original.items():
            if path != Path("app.json"):
                self.assertEqual(result[path], data)
        self.assertNotIn(MODULE / "web/prepare.mjs", result)
        self.assertNotIn(MODULE / "web/sdk.generated.mjs", result)
        (self.app / "report.ts").write_text("export const customized = true;")
        before = self.snapshot()
        setup(self.app, web=True)
        sdk = self.module / "web/sdk.generated.mjs"
        self.assertGreater(sdk.stat().st_size, 0)
        before[sdk.relative_to(self.app)] = sdk.read_bytes()
        self.assertEqual(self.snapshot(), before)
        setup(self.app, web=True)
        self.assertEqual(self.snapshot(), before)
        self.assertFalse((self.app / "node_modules").exists())

    def test_registration_uses_exacts_package_map_and_list_defaults(self):
        for value, expected in (
            ({"local/meter": {"config": 1}}, {"local/meter": {"config": 1}, PACKAGE: {}}),
            (None, [PACKAGE]),
        ):
            with self.subTest(value=value), TemporaryDirectory() as temp:
                app = Path(temp)
                (app / "app.contract").touch()
                manifest = app / "app.json"
                manifest.write_text(json.dumps({"packages": value} if value else {}))
                setup(app)
                self.assertEqual(json.loads(manifest.read_bytes())["packages"], expected)

    def test_collision_or_redirect_leaves_the_app_untouched(self):
        for name in ("report.ts", "build-id.ts", str(MODULE), "modules/reporter-link"):
            with self.subTest(name=name):
                path = self.app / name
                if name.endswith("-link"):
                    path = self.module
                    path.symlink_to(self.app / "modules/meter", target_is_directory=True)
                else:
                    path.write_text("mine")
                before = self.snapshot()
                with self.assertRaises(ValueError):
                    setup(self.app)
                self.assertEqual(before, self.snapshot())
                path.unlink()

    def test_registered_name_does_not_allow_installing_into_a_different_module(self):
        setup(self.app)
        (self.module / "module.contract").write_text("module:\n  async read() -> string\n")
        before = self.snapshot()
        with self.assertRaisesRegex(ValueError, "different module"):
            setup(self.app, web=True)
        self.assertEqual(before, self.snapshot())

    def test_invalid_or_ambiguous_manifest_does_not_install_any_files(self):
        for value in ('{"packages":1}', '{"name":"one","name":"two"}', '[]'):
            self.manifest.write_text(value)
            before = self.snapshot()
            with self.assertRaises(ValueError):
                setup(self.app)
            self.assertEqual(before, self.snapshot())

    def test_publication_failure_rolls_back_new_files_and_leaves_existing_modules(self):
        before = self.snapshot()
        with patch.object(Path, "replace", side_effect=OSError("failed rename")):
            with self.assertRaisesRegex(OSError, "failed rename"):
                setup(self.app)
        self.assertEqual(self.snapshot(), before)

    def test_concurrent_manifest_change_is_preserved_and_the_new_module_is_removed(self):
        previous = os.link

        def change(source, dest):
            previous(source, dest)
            self.manifest.write_text('{"name":"Changed"}')

        with patch("os.link", side_effect=change):
            with self.assertRaisesRegex(ValueError, "changed during setup"):
                setup(self.app)
        self.assertEqual(json.loads(self.manifest.read_text()), {"name": "Changed"})
        self.assertFalse(self.module.exists())
        self.assertFalse((self.app / "report.ts").exists())
