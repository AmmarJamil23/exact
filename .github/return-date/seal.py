"""Build the Loans example with the day picker from the pinned release tree."""
import json
import os
from pathlib import Path
from build import build
from capture import logged, read, sha, write

pin = os.environ["PRODUCT"] + " " + os.environ["PRODUCT_TREE"]
out = Path(os.environ["RUNNER_TEMP"]).resolve() / "book"
source = Path(os.environ["GITHUB_WORKSPACE"]).resolve(strict=True)


def clean():
    assert Path.cwd() == source
    assert pin == read("git", "show", "-s", "--format=%H %T")
    assert not read("git", "status", "--porcelain")


def main():
    clean()
    assert Path(os.environ["CARGO_TARGET_DIR"]) == source / "target"
    assert not Path("target").exists()
    logged(out / "bun.log", "bun", "install", "--frozen-lockfile", timeout=300)
    logged(out / "fetch.log", "cargo", "fetch", "--locked", timeout=900)
    log = out / "tools.log"
    logged(log, "cargo", "build", "--locked", "--offline", "-p", "exact-apple-tool",
           "--message-format=json", timeout=2400)
    units = [json.loads(s) for s in log.read_text().splitlines() if s.startswith("{")]
    units = [u for u in units if u.get("reason") == "compiler-artifact"]
    assert units and all(u["fresh"] is False for u in units)
    tool, = [Path(u["executable"]) for u in units
             if u["target"]["name"] == "exact-apple-tool" and u["executable"]]
    assert tool.samefile("target/debug/exact-apple-tool")
    write(out / "source.json", dict(pin=pin, units=len(units), tool=sha(tool)))
    clean()
    result = out / "loans"
    result.mkdir()
    build(Path(__file__).resolve().parent, result)
    clean()
    paths = json.loads((result / "product.json").read_bytes())["result"]
    bin = Path(paths["executable"]).resolve(strict=True)
    assert source in bin.parents
    links = bin.parent.parent / "Links.swift"
    picked = [s for s in links.read_text().splitlines()
              if "SceneDatePicker" in s or "ButtonEnvironment.install(" in s]
    write(out / "selected.json", dict(lines=picked, links=sha(links),
        picker=sha(Path("apple/swift/DatePicker.swift")),
        architecture=read("lipo", "-archs", bin),
        build=read("xcrun", "vtool", "-show-build", bin)))
    assert any("SceneDatePicker" in s for s in picked)


if __name__ == "__main__":
    main()
