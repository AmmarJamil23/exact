"""Retain the Exact release build and check that the simulator installs that app."""
import hashlib
import json
import os
import plistlib
import subprocess
import sys
import tarfile
from tempfile import TemporaryDirectory
from pathlib import Path


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def call(*args):
    return subprocess.check_output(list(map(str, args)), text=True).strip()


def inventory(bundle, expected):
    bundle = bundle.resolve(strict=True)
    info = plistlib.loads((bundle / "Info.plist").read_bytes())
    require(info["CFBundleIdentifier"] == expected, "Wrong app")
    platforms = info.get("CFBundleSupportedPlatforms")
    require(platforms is None or "iPhoneSimulator" in platforms, "Wrong platform")
    call("codesign", "--verify", "--strict", bundle)
    exe = bundle / info["CFBundleExecutable"]
    require(exe.parent == bundle and exe.resolve().parent == bundle, "Bad executable path")
    files = {}
    for path in sorted(bundle.rglob("*")):
        rel = str(path.relative_to(bundle))
        if path.is_symlink():
            require(path.resolve(strict=True).is_relative_to(bundle), "Link outside bundle")
            files[rel] = {"link": os.readlink(path)}
        elif path.is_file():
            with path.open("rb") as f:
                files[rel] = hashlib.file_digest(f, "sha256").hexdigest()
        else:
            require(path.is_dir(), rel)
    require(isinstance(files.get(exe.name), str), "Missing executable")
    uuid = call("dwarfdump", "--uuid", exe).replace(str(exe), exe.name)
    require(bool(uuid), "Missing UUID")
    return dict(executable=exe.name, uuid=uuid, files=files)


def write(path, value):
    with path.open("x") as f:
        json.dump(value, f, indent=2)


def archive_id(path):
    with path.open("rb") as f:
        return hashlib.file_digest(f, "sha256").hexdigest()


def restore(archive, name, tmp, app_id, manifest):
    with tarfile.open(archive, "r:gz") as tar:
        tar.extractall(tmp, filter="data")
    (app,) = Path(tmp).iterdir()
    require(app.name == name and not app.is_symlink(), "Wrong archive root")
    require(inventory(app, app_id) == manifest, "Archived app changed")
    return app


def main(verb, folder, app_id, sim):
    out = Path(folder)
    states = json.loads(call("xcrun", "simctl", "list", "-j", "devices"))
    (device,) = (d for ds in states["devices"].values() for d in ds if d["udid"] == sim)
    write(out / f"device-{verb}.json", device)
    if verb == "before":
        require(device["state"] == "Shutdown", "Simulator already booted")
        return
    built = json.loads((out / "build.json").read_bytes())
    require((built["target"], built["trust"]) == ("ios-simulator", "production")
            and "installed" not in built, "Unexpected build")
    name = Path(built["path"])
    require(name.suffix == ".app", "Missing app bundle")
    archive = out / "app.tar.gz"
    saved = out / "bundle.json"
    if verb == "retain":
        require(device["state"] == "Shutdown", "Simulator booted during build")
        app = name.resolve(strict=True)
        manifest = inventory(app, app_id)
        with tarfile.open(archive, "x:gz", compresslevel=3) as tar:
            tar.add(app, arcname=name.name)
        write(saved, dict(bundle=manifest, sha256=archive_id(archive)))
    elif verb == "install":
        require(device["state"] == "Booted", "Simulator not booted")
    else:
        raise ValueError(verb)
    data = json.loads(saved.read_bytes())
    manifest = data["bundle"]
    require(archive_id(archive) == data["sha256"], "Changed archive")
    with TemporaryDirectory() as tmp:
        app = restore(archive, name.name, tmp, app_id, manifest)
        if verb == "install":
            call("xcrun", "simctl", "install", sim, app)
            placed = call("xcrun", "simctl", "get_app_container", sim, app_id, "app")
            installed = inventory(Path(placed).resolve(strict=True), app_id)
            write(out / "installed.json", installed)
            require(installed == manifest, "Installed app differs")


if __name__ == "__main__":
    main(*sys.argv[1:])
