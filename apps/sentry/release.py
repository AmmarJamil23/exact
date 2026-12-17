"""Build an Exact app with a fresh Sentry debug ID outside its source tree."""

import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess

from prepare_android import stage_mapping
from setup_reporter import MODULE, SOURCE, regular


def local_env():
    env = {**os.environ, "SENTRY_CLI_NO_TELEMETRY": "1"}
    env.pop("SENTRY_AUTH_TOKEN", None)
    env.pop("SENTRY_DSN", None)
    return env


def stage_app(app, work, *, android):
    app = app.resolve(strict=True)
    if work.resolve().is_relative_to(app):
        raise ValueError("keep private build files outside the app")
    regular(app / "app.contract")
    replacements = [Path("build-id.ts")]
    if android:
        replacements.append(MODULE / "android/Mapping.kt")
    for path in replacements:
        if (app / path).resolve() != app / path:
            raise ValueError(f"expected a regular placeholder at {path}")
        if regular(app / path).read_bytes() != (SOURCE / path).read_bytes():
            raise ValueError(f"expected the sample's empty placeholder in {path}")

    work.mkdir(mode=0o700)
    source = work / "app"

    ignore = shutil.ignore_patterns(
        ".git", ".env", ".env.*", ".sentryclirc", ".npmrc", "node_modules", "__pycache__",
    )
    aliases = []

    def omit(directory, names):
        ignored = ignore(directory, names)
        for name in set(names) - ignored:
            file = Path(directory) / name
            if file.relative_to(app) in replacements:
                ignored.add(name)
            elif file.is_symlink():
                # keep relative framework aliases, never rewrite a link into another tree.
                if file.readlink().is_absolute() or not file.resolve(strict=True).is_relative_to(app):
                    raise ValueError(f"link outside the app: {file}")
                aliases.append(file.relative_to(app))
        return ignored

    shutil.copytree(app, source, symlinks=True, ignore=omit)
    for link in aliases:
        target = (app / link).resolve().relative_to(app)
        if (source / link).resolve() != source.resolve() / target:
            raise ValueError(f"link changes target in staged app: {link}")
    # keep dependency resolution local without copying the package manager's entire cache.
    if (app / "node_modules").is_dir():
        (source / "node_modules").symlink_to((app / "node_modules").resolve(), target_is_directory=True)
    if android:
        stage_mapping(source / MODULE / "android", work / "mapping.uuid")
    subprocess.run(["bun", SOURCE / "symbols.mjs", "create", source / "build-id.ts"], env=local_env(), check=True)
    return source


def build(platform, app, work):
    source = stage_app(app, work, android=platform == "android")
    if platform == "web":
        with (work / "dist.json").open("xb") as report:
            subprocess.run(["exact", "--static-web", "build", source, "--map", "--out", work / "dist",
                            "--json"], env=local_env(), stdout=report, check=True)
        bytecode = None
    else:
        symbols = work / "symbols"
        symbols.mkdir()
        subprocess.run(["contract", "build", source / "app.contract", "--map", "-o", symbols / "app.plan"],
                       env=local_env(), check=True)
        bytecode = symbols / "app.ibc"
    stage_maps(work, work / "upload", bytecode)


def web_asset(work):
    maps = json.loads(regular(work / "dist.json").read_bytes())["result"].get("app_source_maps", {})
    assets = list((work / "dist/assets").glob("app.*.mjs"))
    if len(assets) != 1 or list(maps) != ["assets/" + assets[0].name]:
        raise ValueError("expected exactly one mapped app asset in dist")
    return regular(assets[0])


def stage_maps(work, out, bytecode):
    identifier = regular(work / "app/build-id.ts")
    if bytecode is None:
        args = ["stage-web", identifier, work / "dist.json", web_asset(work)]
    else:
        args = ["stage", identifier, work / "symbols", regular(bytecode)]
    subprocess.run(["bun", SOURCE / "symbols.mjs", *args, out], env=local_env(), check=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("platform", choices=("web", "native", "android"))
    parser.add_argument("app", type=Path, help="app with local/reporter already prepared")
    parser.add_argument("work", type=Path, help="new private build directory")
    args = parser.parse_args()
    try:
        build(args.platform, args.app, args.work)
    except (OSError, ValueError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"release preparation failed: {error}\n")
    if args.platform == "web":
        print(f"Web build ready. Publish only {args.work / 'dist'}.")
    else:
        print(f"Build your native app from {args.work / 'app'}. Keep {args.work / 'symbols'} private.")
