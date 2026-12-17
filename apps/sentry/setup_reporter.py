"""Install the app-owned reporter and prepare selected SDKs for a build."""

import argparse
from contextlib import ExitStack
import json
import os
from pathlib import Path
import shutil
import subprocess
from tempfile import TemporaryDirectory


SOURCE = Path(__file__).resolve().parent
MODULE = Path("modules/reporter")
PACKAGE = "local/reporter"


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


def publish(stage, app, undo):
    for source in sorted(stage.iterdir()):
        dest = app / source.name
        if dest.is_symlink():
            raise ValueError(f"refusing to follow {dest}")
        if source.is_dir():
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


def setup(app, *, web=False):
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
        if not registered:
            register(work, document)
        if web:
            output = stage / MODULE / "web/sdk.generated.mjs"
            output.parent.mkdir(parents=True, exist_ok=True)
            with output.open("xb") as sdk:
                subprocess.run(["bun", "modules/reporter/web/prepare.mjs", "--stdout"], cwd=SOURCE,
                               stdout=sdk, check=True)
        replacement = work / "app.json"
        if not registered:
            replacement.write_text(json.dumps(document, indent=2, ensure_ascii=False, allow_nan=False) + "\n")
            shutil.copymode(manifest, replacement)
        publish(stage, app, undo)
        if regular(manifest).read_bytes() != original:
            raise ValueError("app.json changed during setup")
        if not registered:
            replacement.replace(manifest)
        undo.pop_all()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("app", type=Path, help="existing app directory")
    parser.add_argument("--web", action="store_true", help="bundle the pinned browser SDK")
    args = parser.parse_args()
    try:
        setup(args.app, web=args.web)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"reporter setup failed: {error}\n")
    print(f"Prepared local/reporter in {args.app}. Call initialize in your app after consent.")
