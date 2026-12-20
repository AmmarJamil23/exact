"""Retain the Exact release build and check that the simulator installs that app."""
import hashlib
import json
import os
import plistlib
import subprocess
import sys
from pathlib import Path


def require(ok, reason):
    if not ok:
        raise ValueError(reason)


def call(*args):
    return subprocess.check_output(list(map(str, args)), text=True).strip()


def inventory(bundle, expected):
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
    app = Path(built["path"]).resolve(strict=True)
    require(app.suffix == ".app", "Missing app bundle")
    manifest = inventory(app, app_id)
    saved = out / "bundle.json"
    if verb == "retain":
        require(device["state"] == "Shutdown", "Simulator booted during build")
        write(saved, manifest)
        archive = out / "app.zip"
        require(not archive.exists(), "Duplicate app")
        call("ditto", "-c", "-k", "--keepParent", app, archive)
        # Keep the dSYM of the installed bytes so we can name samples
        # later without profiling the build machine.
        dsym = app.with_suffix(".dSYM")
        dwarf = dsym / "Contents/Resources/DWARF" / manifest["executable"]
        require(dsym == dsym.resolve(strict=True) and dsym in dwarf.resolve(strict=True).parents, "Bad dSYM path")
        symbol_id = call("dwarfdump", "--uuid", dwarf).split()[:3]
        require(len(symbol_id) == 3 and symbol_id == manifest["uuid"].split()[:3], "Other binary's symbols")
        receipt = dict(uuid=symbol_id[1], sha256=hashlib.sha256(dwarf.read_bytes()).hexdigest())
        call("ditto", "-c", "-k", "--keepParent", dsym, out / "symbols.zip")
        write(out / "symbols.json", receipt)
    elif verb == "install":
        require(device["state"] == "Booted", "Simulator not booted")
        require(manifest == json.loads(saved.read_bytes()), "App changed before install")
        call("xcrun", "simctl", "install", sim, app)
        placed = call("xcrun", "simctl", "get_app_container", sim, app_id, "app")
        installed = inventory(Path(placed).resolve(strict=True), app_id)
        write(out / "installed.json", installed)
        require(installed == manifest, "Installed app differs")
    else:
        raise ValueError(verb)


if __name__ == "__main__":
    main(*sys.argv[1:])
