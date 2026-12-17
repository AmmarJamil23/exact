"""Check a prepared Exact release and optionally upload the verified files to Sentry."""

import argparse
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess
from tempfile import TemporaryDirectory

from release import local_env, stage_maps
from setup_reporter import SOURCE, matches, regular


CLI = ["bunx", "sentry@4.8.0"]


def sentry(directory, *args, credentials=None):
    env = local_env()
    if credentials:
        env.update(credentials)
    result = subprocess.run([*CLI, *args, "--json"], cwd=directory, env=env, check=True, stdout=subprocess.PIPE)
    return json.loads(result.stdout)


def verify_maps(work, stage, bytecode):
    bundle = stage / "maps"
    stage_maps(work, bundle, bytecode)
    if not matches(bundle, work / "upload"):
        raise ValueError("private upload files differ from the reviewed build")
    record = sentry(stage, "sourcemaps", "resolve", bundle)
    if record.get("total") != 1 or record.get("resolved") != 1 or record.get("withDebugId") != 1:
        raise ValueError("expected exactly one source map with a debug ID")
    file, = record["files"]
    original, = bundle.glob("*.mjs")
    expected = json.loads((bundle / (original.name + ".map")).read_bytes())["debug_id"]
    if file.get("path") != original.name or file.get("debugId") != expected:
        raise ValueError("resolved source map does not match the build ID")
    print(f"Source map {original.name}  {expected}")
    return ["sourcemaps", "upload", "--no-rewrite", "--wait", bundle]


def native(stage, binary, symbols):
    private = stage / "native" / regular(symbols).name
    private.parent.mkdir()
    shutil.copyfile(symbols, private)
    command = ["bun", SOURCE / "native-symbols.mjs", "check", regular(binary).absolute(), private]
    objects = json.loads(subprocess.check_output(command, cwd=stage, env=local_env()))
    args = ["debug-files", "upload", "--no-sources", "--require-all"]
    for obj in objects:
        args.extend(["--id", obj["debugId"]])
    preview = sentry(stage, *args, "--no-upload", private)
    ids = sorted(obj["debugId"] for obj in objects)
    if not ids or sorted(file["debugId"] for file in preview["files"]) != ids:
        raise ValueError("native debug IDs differ from the packaged binary")
    print(f"Native symbols {symbols.name}  {', '.join(ids)}")
    return [*args, "--wait", private]


def android(work, stage, play):
    dex = play / "dex/classes.dex"
    if list(dex.parent.glob("classes*.dex")) != [dex]:
        raise ValueError("expected a single classes.dex")
    symbols = play / "unstripped"
    mapping = stage / "mapping.txt"
    shutil.copyfile(regular(symbols / mapping.name), mapping)
    command = ["bun", SOURCE / "native-symbols.mjs", "r8", regular(work / "mapping.uuid"), mapping,
               regular(dex).absolute()]
    uuid = subprocess.check_output(command, cwd=stage, env=local_env(), text=True).strip()
    args = ["debug-files", "proguard", "upload", "--require-one", "--uuid", uuid, mapping]
    preview = sentry(stage, *args, "--no-upload")
    if [entry["uuid"] for entry in preview["mappings"]] != [uuid]:
        raise ValueError("unexpected R8 mapping ID")
    print(f"R8 mapping  {uuid}")
    lib = "libexact_android.so"
    return [args, native(stage, play / "lib/arm64-v8a" / lib, symbols / lib)]


def apple_files(app, dsym):
    root = app / "Contents" if (app / "Contents").is_dir() else app
    info = plistlib.loads(regular(root / "Info.plist").read_bytes())
    name = info.get("CFBundleExecutable")
    if not isinstance(name, str) or not name or name.startswith(".") or Path(name).name != name:
        raise ValueError("invalid bundle executable")
    binary = root / "MacOS" / name if root != app else root / name
    bytecode = root / "Resources/app.ibc" if root != app else root / "app.ibc"
    return bytecode, binary, dsym / "Contents/Resources/DWARF" / name


def prepare(stage, work, *, play=None, apple=None, bytecode=None):
    commands = []
    if play:
        bytecode = play / "assets/app.ibc"
        commands.extend(android(work, stage, play))
    elif apple:
        bytecode, binary, symbols = apple_files(*apple)
        commands.append(native(stage, binary, symbols))
    commands.append(verify_maps(work, stage, bytecode))
    return commands


def run(work, *, upload=False, **targets):
    credentials = {key: os.environ.get(key) for key in ("SENTRY_ORG", "SENTRY_PROJECT", "SENTRY_AUTH_TOKEN")}
    if upload and not all(credentials.values()):
        raise ValueError("--upload requires SENTRY_ORG, SENTRY_PROJECT and SENTRY_AUTH_TOKEN")
    with TemporaryDirectory() as temp:
        stage = Path(temp)
        commands = prepare(stage, work.absolute(), **targets)
        if not upload:
            print("Checks passed. No upload requested.")
            return
        for command in commands:
            result = sentry(stage, *command, credentials=credentials)
            if result.get("org") != credentials["SENTRY_ORG"] or result.get("project") != credentials["SENTRY_PROJECT"]:
                raise ValueError("unexpected upload destination in Sentry response")
            print(f"{result['org']}/{result['project']}  uploaded {result['filesUploaded']}")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__, allow_abbrev=False)
    parser.add_argument("work", type=Path, help="private directory created by release.py")
    target = parser.add_mutually_exclusive_group()
    target.add_argument("--bytecode", type=Path, help="native app.ibc or update, source map only")
    target.add_argument("--play", type=Path, help="Android Play input directory including unstripped symbols")
    target.add_argument("--apple", type=Path, nargs=2, metavar=("APP", "DSYM"), help="Apple app and unpacked dSYM")
    parser.add_argument("--upload", action="store_true", help="send the verified files to the configured project")
    args = parser.parse_args()
    try:
        run(**vars(args))
    except (OSError, KeyError, ValueError, plistlib.InvalidFileException, subprocess.CalledProcessError) as error:
        parser.exit(1, f"Sentry release check failed: {error}\n")
