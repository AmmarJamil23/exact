import hashlib
import json
import os
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from unittest.mock import patch
from zipfile import ZipFile, ZipInfo

from prepare_android import CORE, REPLAY
from setup_reporter import INTERNET, MODULE, PACKAGE, setup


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

    def test_android_adds_one_permission_and_only_selected_libraries(self):
        self.manifest.write_text('{"android":{"permissions":["android.permission.CAMERA"],"name":"app"}}')
        setup(self.app)
        with patch("setup_reporter.libraries", return_value={CORE: b"core"}) as provider:
            setup(self.app, android=True)
            provider.assert_called_once_with(replay=False)
            before = self.snapshot()
            setup(self.app, android=True)
            self.assertEqual(before, self.snapshot())
        self.assertEqual(json.loads(self.manifest.read_bytes())["android"], {
            "permissions": ["android.permission.CAMERA", INTERNET], "name": "app",
        })
        self.assertNotIn(MODULE / "android" / REPLAY, before)
        with patch("setup_reporter.libraries", return_value={CORE: b"core", REPLAY: b"replay"}) as provider:
            setup(self.app, android=True, replay=True)
            provider.assert_called_once_with(replay=True)
        self.assertEqual((self.module / "android" / REPLAY).read_bytes(), b"replay")
        with self.assertRaisesRegex(ValueError, "already present"):
            setup(self.app, android=True)

    def test_failed_sdk_verification_does_not_change_permissions_or_sources(self):
        before = self.snapshot()
        with patch("setup_reporter.libraries", side_effect=ValueError("checksum mismatch")):
            with self.assertRaisesRegex(ValueError, "checksum"):
                setup(self.app, android=True)
        with self.assertRaisesRegex(ValueError, "requires --android"):
            setup(self.app, replay=True)
        self.assertEqual(before, self.snapshot())

    def test_cached_apple_archive_requires_matching_bytes_and_preserves_framework_aliases(self):
        archive = self.app / "apple.zip"
        mac = "Sentry-Dynamic.xcframework/macos-arm64_x86_64/Sentry.framework/"
        with ZipFile(archive, "w") as zip_file:
            zip_file.writestr(mac + "Versions/A/Sentry", b"mac")
            for path, target in (("Versions/Current", "A"), ("Sentry", "Versions/Current/Sentry")):
                alias = ZipInfo(mac + path)
                alias.create_system = 3
                alias.external_attr = 0o120777 << 16
                zip_file.writestr(alias, target)
            zip_file.writestr("Sentry-Dynamic.xcframework/ios-arm64/Sentry.framework/Sentry", b"ios")
        before = self.snapshot()
        with self.assertRaisesRegex(ValueError, "checksum mismatch"):
            setup(self.app, macos=True, apple_archive=archive)
        self.assertEqual(before, self.snapshot())
        framework = self.module / "macos/Frameworks/macosx/Sentry.framework"
        with patch("setup_reporter.APPLE_SHA", hashlib.sha256(archive.read_bytes()).hexdigest()):
            setup(self.app, macos=True, apple_archive=archive)
            self.assertEqual((framework / "Sentry").read_bytes(), b"mac")
            self.assertTrue((framework / "Sentry").is_symlink())
            self.assertFalse((self.module / "ios").exists())
            setup(self.app, macos=True, apple_archive=archive)
            (framework / "Versions/A/Sentry").write_bytes(b"other")
            before = self.snapshot()
            with self.assertRaisesRegex(ValueError, "refusing to overwrite"):
                setup(self.app, ios=True, macos=True, apple_archive=archive)
            self.assertEqual(before, self.snapshot())

    def test_ai_tracing_is_optional_and_can_be_added_after_setup(self):
        helper = self.app / "report-ai.ts"
        setup(self.app)
        self.assertFalse(helper.exists())
        setup(self.app, ai=True)
        self.assertIn("function traceAI", helper.read_text())
        before = self.snapshot()
        setup(self.app, ai=True)
        self.assertEqual(self.snapshot(), before)
        helper.write_text("mine")
        setup(self.app)
        with self.assertRaisesRegex(ValueError, "refusing to overwrite"):
            setup(self.app, ai=True)
        self.assertEqual(helper.read_text(), "mine")

    def test_conflicting_ai_helper_rolls_back_first_install(self):
        (self.app / "report-ai.ts").write_text("mine")
        before = self.snapshot()
        with self.assertRaisesRegex(ValueError, "refusing to overwrite"):
            setup(self.app, ai=True)
        self.assertEqual(self.snapshot(), before)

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
