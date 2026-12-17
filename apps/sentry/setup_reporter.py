"""Install the app-owned reporter and prepare selected SDKs for a build."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory

from prepare_android import REPLAY, download, libraries


SOURCE = Path(__file__).resolve().parent
MODULE = Path("modules/reporter")
PACKAGE = "local/reporter"
INTERNET = "android.permission.INTERNET"
APPLE_URL = "https://github.com/getsentry/sentry-cocoa/releases/download/9.37.0/Sentry-Dynamic.xcframework.zip"
APPLE_SHA = "40097bd9529d42ac221e4a4de08b183cda39580d09744036ea66787f7edeba37"


def unique_keys(pairs):
    result = dict(pairs)
    if len(result) != len(pairs):
        raise ValueError("duplicate key in app.json")
    return result


def regular(path):
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"expected a regular file at {path}")
    return path


def register(work, document):
    # let exact decide how to add a package. keep the app's unrelated keys in their original order.
    manifest = work / "app.json"
    manifest.write_text(json.dumps({"packages": document.get("packages")}, allow_nan=False))
    subprocess.run(["exact", "module", "new", "reporter"], cwd=work, stdout=subprocess.DEVNULL, check=True)
    document["packages"] = json.loads(manifest.read_bytes())["packages"]


def sources():
    yield Path("report.ts")
    yield Path("build-id.ts")
    yield MODULE / "module.contract"
    yield MODULE / ".gitignore"
    for pattern in ("apple/*.swift", "android/*.kt", "web/*.mjs"):
        for file in sorted((SOURCE / MODULE).glob(pattern)):
            if file.name not in ("prepare.mjs", "sdk.generated.mjs"):
                yield file.relative_to(SOURCE)


def stage_sources(app, stage, registered):
    module = app / MODULE
    for folder in (app / "modules", module, module / "web", module / "android", module / "apple"):
        if folder.is_symlink() or (folder.exists() and not folder.is_dir()):
            raise ValueError(f"expected a directory at {folder}")
    if registered:
        # the app owns the implementation after setup. never replace its sources on a rebuild.
        for path in sources():
            regular(app / path)
        declaration = MODULE / "module.contract"
        if (app / declaration).read_bytes() != (SOURCE / declaration).read_bytes():
            raise ValueError("local/reporter has a different module contract")
        return
    for path in (app / MODULE, app / "report.ts", app / "build-id.ts"):
        if path.is_symlink() or path.exists():
            raise ValueError(f"refusing to overwrite {path}")
    for path in sources():
        target = stage / path
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(regular(SOURCE / path), target)


def stage_apple(work, stage, slices, archive):
    data = download(APPLE_URL, APPLE_SHA, archive=archive)
    zip_path = work / "apple.zip"
    zip_path.write_bytes(data)
    for source, target in slices:
        name = f"Sentry-Dynamic.xcframework/{source}/Sentry.framework"
        # macos frameworks depend on relative aliases. extract only these pinned slices.
        subprocess.run(["unzip", "-q", zip_path, name + "/*", "-d", work], check=True)
        framework = stage / MODULE / target / "Sentry.framework"
        framework.parent.mkdir(parents=True, exist_ok=True)
        (work / name).rename(framework)


def matches(source, dest):
    if source.is_symlink() or dest.is_symlink():
        return source.is_symlink() and dest.is_symlink() and source.readlink() == dest.readlink()
    if source.is_file():
        return dest.is_file() and source.read_bytes() == dest.read_bytes()
    if not dest.is_dir() or {p.name for p in source.iterdir()} != {p.name for p in dest.iterdir()}:
        return False
    return all(matches(entry, dest / entry.name) for entry in source.iterdir())


def publish(stage, app, undo):
    for source in sorted(stage.iterdir()):
        dest = app / source.name
        if dest.is_symlink():
            raise ValueError(f"refusing to follow {dest}")
        if source.name == "Sentry.framework":
            if not dest.exists():
                source.rename(dest)
                undo.callback(dest.rename, source)
            elif not matches(source, dest):
                raise ValueError(f"refusing to overwrite {dest}")
        elif source.is_dir():
            if not dest.exists():
                dest.mkdir()
                undo.callback(dest.rmdir)
            if not dest.is_dir():
                raise ValueError(f"expected a directory at {dest}")
            publish(source, dest, undo)
        elif dest.exists():
            if regular(dest).read_bytes() != source.read_bytes():
                raise ValueError(f"refusing to overwrite {dest}")
        else:
            os.link(source, dest)
            undo.callback(dest.unlink)


def stage_android(app, stage, document, replay):
    settings = document.setdefault("android", {})
    if not isinstance(settings, dict) or not isinstance(settings.setdefault("permissions", []), list):
        raise ValueError("expected an array in app.json android.permissions")
    permissions = settings["permissions"]
    if not replay and (app / MODULE / "android" / REPLAY).exists():
        raise ValueError("replay library already present, pass --replay or use a fresh checkout")
    folder = stage / MODULE / "android"
    folder.mkdir(parents=True, exist_ok=True)
    for name, data in libraries(replay=replay).items():
        (folder / name).write_bytes(data)
    if INTERNET in permissions:
        return False
    permissions.append(INTERNET)
    return True


def setup(app, *, web=False, android=False, replay=False, ai=False, ios=False, ios_simulator=False, macos=False,
          apple_archive=None):
    if replay and not android:
        raise ValueError("--replay requires --android")
    slices = []
    if ios:
        slices.append(("ios-arm64", "ios/Frameworks/iphoneos"))
    if ios_simulator:
        slices.append(("ios-arm64_x86_64-simulator", "ios/Frameworks/iphonesimulator"))
    if macos:
        slices.append(("macos-arm64_x86_64", "macos/Frameworks/macosx"))
    if apple_archive and not slices:
        raise ValueError("--apple-archive requires an Apple target")
    app = app.resolve(strict=True)
    regular(app / "app.contract")
    manifest = regular(app / "app.json")
    original = manifest.read_bytes()
    document = json.loads(original, object_pairs_hook=unique_keys)
    if not isinstance(document, dict):
        raise ValueError("expected an object in app.json")
    packages = document.get("packages")
    if packages is not None and not isinstance(packages, (list, dict)):
        raise ValueError("app.json packages must be an array or object")
    registered = packages is not None and PACKAGE in packages
    with TemporaryDirectory(dir=app) as temp, ExitStack() as undo:
        work = Path(temp)
        stage = work / "install"
        stage.mkdir()
        stage_sources(app, stage, registered)
        if ai:
            shutil.copyfile(regular(SOURCE / "report-ai.ts"), stage / "report-ai.ts")
        if not registered:
            register(work, document)
        changed = not registered
        if android and stage_android(app, stage, document, replay):
            changed = True
        if slices:
            stage_apple(work, stage, slices, apple_archive)
        if web:
            output = stage / MODULE / "web/sdk.generated.mjs"
            output.parent.mkdir(parents=True, exist_ok=True)
            with output.open("xb") as sdk:
                subprocess.run(["bun", "modules/reporter/web/prepare.mjs", "--stdout"], cwd=SOURCE,
                               stdout=sdk, check=True)
        replacement = work / "app.json"
        if changed:
            replacement.write_text(json.dumps(document, indent=2, ensure_ascii=False, allow_nan=False) + "\n")
            shutil.copymode(manifest, replacement)
        publish(stage, app, undo)
        if regular(manifest).read_bytes() != original:
            raise ValueError("app.json changed during setup")
        if changed:
            replacement.replace(manifest)
        undo.pop_all()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="existing app directory")
    parser.add_argument("--web", action="store_true", help="bundle the pinned browser SDK")
    parser.add_argument("--android", action="store_true", help="add the Android libraries and INTERNET permission")
    parser.add_argument("--replay", action="store_true", help="include Android's optional replay library")
    parser.add_argument("--ai", action="store_true", help="add the optional TypeScript AI tracing helper")
    parser.add_argument("--ios", action="store_true", help="stage the iOS device framework")
    parser.add_argument("--ios-simulator", action="store_true", help="stage the iOS Simulator framework")
    parser.add_argument("--macos", action="store_true", help="stage the macOS framework")
    parser.add_argument("--apple-archive", type=Path, help="reuse and verify a local Sentry-Dynamic.xcframework.zip")
    args = parser.parse_args()
    try:
        setup(**vars(args))
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"reporter setup failed: {error}\n")
    print(f"Prepared local/reporter in {args.app}. Call initialize in your app after consent.")
