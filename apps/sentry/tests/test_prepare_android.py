from io import BytesIO
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from uuid import UUID
from zipfile import ZipFile

from prepare_android import stage_library, stage_mapping


def archive(files):
    result = BytesIO()
    with ZipFile(result, "w") as output:
        for name, data in files.items():
            output.writestr(name, data)
    return result.getvalue()


def library(components):
    return archive({
        "AndroidManifest.xml": (
            '<manifest xmlns:android="http://schemas.android.com/apk/res/android">'
            '<uses-sdk android:minSdkVersion="21"/>' + components + "</manifest>"
        ),
        "proguard.txt": "-keep class Sample",
        "classes.jar": archive({"Sample.class": b"test"}),
        "res/values/values.xml": b"<resources/>",
    })


class LibraryTest(unittest.TestCase):
    def test_mapping_uuid_is_bound_to_one_build(self):
        with TemporaryDirectory() as temp:
            folder = Path(temp)
            id_file = folder / "mapping.uuid"
            stage_mapping(folder, id_file)
            identifier = id_file.read_text().strip()
            self.assertEqual(UUID(identifier).version, 4)
            source = (folder / "Mapping.kt").read_text()
            self.assertIn(f'const val MAPPING_ID = "{identifier}"', source)
            with self.assertRaises(FileExistsError):
                stage_mapping(folder, id_file)
            self.assertEqual(id_file.read_text().strip(), identifier)
            self.assertEqual((folder / "Mapping.kt").read_text(), source)

    def test_only_the_known_startup_providers_are_removed(self):
        providers = (
            '<application><provider android:name="io.sentry.android.core.SentryInitProvider"/>'
            '<provider android:name="io.sentry.android.core.SentryPerformanceProvider"/></application>'
        )
        with ZipFile(BytesIO(stage_library(library(providers)))) as sdk:
            manifest = sdk.read("AndroidManifest.xml")
            self.assertIn(b"minSdkVersion", manifest)
            self.assertNotIn(b"application", manifest)
        with self.assertRaises(ValueError):
            stage_library(library(providers.replace("InitProvider", "OtherProvider")))
        with self.assertRaises(ValueError):
            stage_library(library(providers), replay=True)

    def test_replay_resources_and_shrinker_rules_reach_the_builder(self):
        with ZipFile(BytesIO(stage_library(library(""), replay=True))) as sdk:
            self.assertEqual(sdk.read("res/values/values.xml"), b"<resources/>")
            self.assertNotIn("proguard.txt", sdk.namelist())
            with ZipFile(BytesIO(sdk.read("classes.jar"))) as classes:
                self.assertEqual(classes.read("Sample.class"), b"test")
                rules = classes.read("META-INF/com.android.tools/r8/replay.pro")
                self.assertIn(b"-keep class Sample", rules)
                self.assertIn(b"-dontwarn androidx.compose.", rules)
