"""Stage the sample's manual-init Android libraries in a temporary app copy."""

import argparse
import hashlib
from io import BytesIO
from pathlib import Path
import shutil
from urllib.request import urlopen
from uuid import uuid4
from xml.etree import ElementTree
from zipfile import ZipFile, ZipInfo


MAVEN = "https://repo.maven.apache.org/maven2"
ANDROIDX = "https://dl.google.com/dl/android/maven2/androidx"
CORE = "sentry-android-core-8.69.0.aar"
REPLAY = "sentry-android-replay-8.69.0.aar"
LIBRARIES = {
    f"{MAVEN}/io/sentry/sentry-android-core/8.69.0/{CORE}":
        "9cd117fdbc0f16e63f14c944a6b73bb9f5afffdd58e552d056b8c9bdb5e31501",
    f"{MAVEN}/io/sentry/sentry/8.69.0/sentry-8.69.0.jar":
        "6dccd17074bdf6d630186b28ce0dcd79ceb34a64ca3ceeed85b9b68b0dc9e29c",
    f"{MAVEN}/com/abovevacant/epitaph/0.2.0/epitaph-0.2.0.jar":
        "83c73b7b47813eb846ee6396c519f651c1678c5586200b4c09e0d36f55164f81",
    f"{ANDROIDX}/annotation/annotation/1.2.0/annotation-1.2.0.jar":
        "9029262bddce116e6d02be499e4afdba21f24c239087b76b3b57d7e98b490a36",
    f"{ANDROIDX}/lifecycle/lifecycle-common/2.2.0/lifecycle-common-2.2.0.jar":
        "63898dabf7cfe5ec5d7ed8b8c2564c1427be876e1496ead95c2703cf59d3734b",
    f"{ANDROIDX}/lifecycle/lifecycle-common-java8/2.2.0/lifecycle-common-java8-2.2.0.jar":
        "a1ec63c1bb973443cb731d78ec336c5e20e7ee35c89cbb32d36f92c55bb02542",
}


def download(url, digest, *, archive=None):
    if archive is not None:
        data = archive.read_bytes()
    else:
        with urlopen(url, timeout=30) as response:
            data = response.read()
    if hashlib.sha256(data).hexdigest() != digest:
        raise ValueError(f"checksum mismatch for {url}")
    return data


def stage_library(data, *, replay=False):
    result = BytesIO()
    with ZipFile(BytesIO(data)) as sdk, ZipFile(result, "w") as output:
        # keep permissions and sdk requirements. only the module can start the sdk.
        manifest = ElementTree.fromstring(sdk.read("AndroidManifest.xml"))
        app = manifest.find("application")
        name = "{http://schemas.android.com/apk/res/android}name"
        # r8 reads embedded rules from the jar that the android builder stages.
        rules = sdk.read("proguard.txt")
        if replay:
            if app is not None:
                raise ValueError("unexpected replay startup components")
            # the canvas recorder never enters the optional compose view walker.
            rules += b"\n-dontwarn androidx.compose.**\n"
        else:
            if app is None or app.attrib or [(node.tag, node.get(name)) for node in app] != [
                ("provider", "io.sentry.android.core.SentryInitProvider"),
                ("provider", "io.sentry.android.core.SentryPerformanceProvider"),
            ]:
                raise ValueError("unexpected SDK startup components")
            manifest.remove(app)
            # the sdk checks these optional classes at runtime.
            rules += b"""
-dontwarn androidx.lifecycle.ProcessLifecycleOwner
-dontwarn androidx.core.app.FrameMetricsAggregator
-dontwarn androidx.core.view.ScrollingView
"""
        classes = BytesIO(sdk.read("classes.jar"))
        with ZipFile(classes, "a") as jar:
            filename = "replay.pro" if replay else "sentry.pro"
            jar.writestr(ZipInfo("META-INF/com.android.tools/r8/" + filename), rules)
        for entry in sdk.infolist():
            if entry.filename == "AndroidManifest.xml":
                output.writestr(entry, ElementTree.tostring(manifest))
            elif entry.filename == "classes.jar":
                output.writestr(entry, classes.getvalue())
            elif entry.filename != "proguard.txt":
                output.writestr(entry, sdk.read(entry))
    return result.getvalue()


def stage_mapping(folder, id_file):
    mapping_id = str(uuid4())
    with id_file.open("x") as out:
        out.write(mapping_id + "\n")
    (folder / "Mapping.kt").write_text(
        f'package exact.local.reporter\n\ninternal const val MAPPING_ID = "{mapping_id}"\n'
    )


def libraries(*, replay=False):
    files = {Path(url).name: download(url, sha) for url, sha in LIBRARIES.items()}
    files[CORE] = stage_library(files[CORE])
    if replay:
        data = download(
            f"{MAVEN}/io/sentry/sentry-android-replay/8.69.0/{REPLAY}",
            "e389d3374101b0fd0f4d753f2d1c12a2039d167e27fbecd8923f18f349730f5b",
        )
        files[REPLAY] = stage_library(data, replay=True)
    return files


def prepare(destination, *, replay=False, mapping_id=None):
    source = Path(__file__).parent
    files = libraries(replay=replay)
    destination.mkdir()
    for name in ("app.contract", "app.json", "app.ts", "report.ts", "build-id.ts"):
        shutil.copyfile(source / name, destination / name)
    shutil.copytree(source / "modules", destination / "modules",
                    ignore=shutil.ignore_patterns("*.aar", "*.jar", "Frameworks", "sdk.generated.mjs"))
    folder = destination / "modules/reporter/android"
    if mapping_id is not None:
        stage_mapping(folder, mapping_id)
    for name, data in files.items():
        with (folder / name).open("xb") as library:
            library.write(data)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("destination", type=Path)
    parser.add_argument("--replay", action="store_true", help="include the optional replay recorder")
    parser.add_argument("--mapping-id", type=Path, help="write a fresh R8 mapping UUID to this new file")
    args = parser.parse_args()
    prepare(args.destination, replay=args.replay, mapping_id=args.mapping_id)
