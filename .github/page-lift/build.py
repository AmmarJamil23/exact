"""Build both arms of #6819 with the same toolchain and absolute input paths."""
import hashlib
import json
import os
import plistlib
import shutil
import sys
import time
import traceback
from pathlib import Path

from class_table import classes
from check import RESULTS, archive, cases, checkout, run, verify, write

PINS = {
    "base": [
        "5e712c4fd6ce2c32e5fa7b9981c59532a8ac39fb",
        "d68ede2d5a58e80c1618d5d3e74d5eb4932d1b5a"
    ],
    "trial": [
        "454d46e2ef212eac76b6e52fce51b9e2500af755",
        "36f50b836f295c7525324b29d93731bcf6108631"
    ]
}
HELLO = Path("apps/hello")
TEMP = Path(os.environ["RUNNER_TEMP"])


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def sheet_menu(rows):
    return (rows
            .replace('  home "/"', '  home "/":\n    sheet "/sheet" modal detents="large"')
            .replace('        if e.name == "home":', '''        if e.name == "home":
          column navigationKey=`${e.id}` position="absolute" inset=0 navigationBar="auto":
            header:
              h1 "Mountains"
            link href="/sheet" padding-top=160:
              text "Open sheet"
        if e.name == "sheet":''')
            .replace("  view:", "  action close:\n    nav = back(nav)\n  view:")
            .replace('navigationScroll="rows":', 'navigationScroll="rows" z-index=(aimed == 0 ? 1 : 2147483645):')
            .replace('h1 "Rows"', 'h1 "Rows"\n              button press=close:\n                text "Close sheet"')
            .replace("button press=mark width", 'button press=mark aria-label="Save place" width'))


def inputs():
    examples = cases()
    rows = examples["rows"]
    start = rows.index('            column id="row-menu"')
    end = rows.index('        if e.name == "detail"', start)
    buttons = ((rows[:start] + rows[end:])
               .replace(' contextmenu=aim contextPopover="row-menu"', "")
               .replace('link href="/detail"', "button press=go")
               .replace("action aim:\n    aimed = aimed + 1", 'action go:\n    nav = push(nav, "/detail")'))
    if "row-menu" in buttons or buttons.count("press=go") != 3:
        raise ValueError("Didn't remove just the menu")
    drag = ((rows[:start] + rows[end:])
            .replace('contextmenu=aim contextPopover="row-menu"',
                     'draggable=true dataTransfer=DataTransfer(text="Meal") dragstart=aim dragend=mark '
                     '-exact-lift-shape="inset(-4px round 10px)"'))
    viewless = rows.replace('position="absolute" inset=0 ', "")
    for name, title, source in [("rows", "Meals", rows), ("flat", "Flat", examples["flat"]),
                                ("sheet", "Peaks", sheet_menu(rows)), ("viewless", "Simple", viewless),
                                ("drag", "Takeaway", drag), ("buttons", "Buttons", buttons)]:
        folder = TEMP / "inputs" / name
        folder.mkdir(exist_ok=True, parents=True)
        config = json.loads((HELLO / "app.json").read_bytes())
        config["name"] = config["short_name"] = config["app"]["name"] = title
        config["id"] = config["app"]["id"] = "org.example." + name
        write(folder / "app.json", config)
        (folder / "app.contract").write_text(source)
        yield folder
    yield HELLO


def build(path, out):
    for file in ("app.contract", "app.json"):
        shutil.copyfile(path / file, out / file)
    config = json.loads((out / "app.json").read_bytes())
    free = shutil.disk_usage(TEMP).free
    if free < 8 * 1024**3:
        raise RuntimeError(f"Only {free} bytes left before build")

    args = ["target/debug/exact-apple-tool", "build", "simulator", "core",
            "--manifest-id", "--app", str(path.resolve() / "app.contract")]
    write(out / "command.json", args)
    receipt = out / "product.json"
    with receipt.open("w") as output, (out / "build.log").open("w") as log:
        run(*args, stdout=output, stderr=log)
    reply = json.loads(receipt.read_bytes())
    if reply["verdict"] != "pass" or reply["exit_code"] != 0:
        raise RuntimeError("Build didn't pass")
    result = reply["result"]
    bundle = Path(result["bundle"]).resolve(strict=True)
    binary = Path(result["executable"]).resolve(strict=True)
    info = plistlib.loads((bundle / "Info.plist").read_bytes())
    if not (info["CFBundleExecutable"] == binary.name == config["name"]
            and binary.parent == bundle and binary.stat().st_size == result["executable_bytes"]
            and info["CFBundleIdentifier"] == config["id"] == result["identifier"]):
        raise ValueError("Wrong app")
    archive(bundle, out)
    write(out / "bundle.json", {str(p.relative_to(bundle)): digest(p)
                               for p in sorted(bundle.rglob("*")) if p.is_file()})
    links = bundle.parent / "Links.swift"
    swift = links.read_bytes() if links.exists() else b""
    compiled = classes(binary.read_bytes())
    write(out / "swift.json", {"generated": digest(links) if swift else None,
                              "menu": "LinkMenu" in compiled,
                              "preview": b"func linkPreviewTarget(" in swift,
                              "lift_container": "LinkMenuContainer" in compiled})
    with (out / "segments.txt").open("w") as f:
        run("xcrun", "size", "-m", binary.name, cwd=bundle, stdout=f)


def main(arm):
    revision, tree = PINS[arm]
    output = RESULTS / arm
    output.mkdir(parents=True)
    checkout(revision)
    verify(revision, tree)
    write(output / "revision.json", {"revision": revision, "tree": tree})
    run("cargo", "build", "--locked", "-p", "exact-apple-tool", "--bin", "exact-apple-tool")
    failures = []
    for path in inputs():
        out = output / path.name
        out.mkdir()
        start = time.monotonic()
        print(f"{arm} {path.name}", flush=True)
        try:
            build(path, out)
        except Exception:
            failures.append(path.name)
            traceback.print_exc()
            (out / "failure.txt").write_text(traceback.format_exc())
            if (out / "build.log").exists():
                print((out / "build.log").read_text()[-2000:])
        finally:
            elapsed = time.monotonic() - start
            write(out / "duration.json", {"build_and_copy_seconds": elapsed,
                                           "free_bytes_after": shutil.disk_usage(TEMP).free})
            verify(revision, tree)
        print(f"{path.name} took {elapsed:.1f} s", flush=True)
    if failures:
        raise RuntimeError(failures)


if __name__ == "__main__":
    main(sys.argv[1])
