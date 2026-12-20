"""Make the same small change to the local and signed-in Notebooks for #3712."""
from contextlib import contextmanager
from hashlib import file_digest
import json
import os
from pathlib import Path
import plistlib
import shutil
import subprocess as sp
import sys
import time
from appkit import archive

HERE = Path(__file__).resolve().parent
ROOT = Path.cwd()
TEMP = Path(os.environ["RUNNER_TEMP"])
PINS = json.loads((HERE / "data-pins.json").read_bytes())
SOURCES = {
    "local": ROOT / "apps/notes/fixtures/local/app.contract",
    "account": ROOT / "apps/notes/release/app.contract",
    "hello": ROOT / "apps/hello/app.contract",
}
EXAMPLE = "check_notebook_defaults"


def write(p, value):
    p.write_text(json.dumps(value, indent=2) + "\n")


def git(*args):
    return sp.check_output(["git", *args])


def clean():
    if git("status", "--porcelain"):
        raise ValueError("Dirty checkout")


def sha(p):
    with p.open("rb") as file:
        return file_digest(file, "sha256").hexdigest()


def build_driver(d):
    clean()
    helper = ROOT / f"apple/tool/examples/{EXAMPLE}.rs"
    driver = (HERE / "measure.rs").read_bytes()
    helper.parent.mkdir(exist_ok=True)
    with helper.open("xb") as stream:
        stream.write(driver)
    messages = TEMP / f"{d.name}-helper.jsonl"
    try:
        with messages.open("w") as out, (d / "helper.log").open("w") as log:
            sp.run(["cargo", "build", "--offline", "--locked", "--message-format=json-render-diagnostics",
                    "-p", "exact-apple-tool", "--example", EXAMPLE], stdout=out, stderr=log, check=True)
    finally:
        assert helper.read_bytes() == driver
        helper.unlink()
    clean()
    events = map(json.loads, messages.read_bytes().splitlines())
    executable, = {Path(r["executable"]) for r in events if r["reason"] == "compiler-artifact"
                   and r["target"]["name"] == EXAMPLE and r["executable"]}
    write(d / "helper.json", dict(source=sha(HERE / "measure.rs"), binary=sha(executable)))
    return executable


def once(source, before, after):
    if source.count(before) != 1:
        raise ValueError("Input changed: " + before)
    return source.replace(before, after)


def example(original, app, case):
    if case == "plain":
        return original
    fields = "type Note = {\n  id: string,\n  title: string,"
    if case == "defaults":
        source = once(original, fields, '''type Note = {
  id: string = "unused",
  title: string = "New note",''')
        if app == "local":
            return once(source, "notes.add(Note(title=draft, ", "notes.add(Note(")
        return source
    suffix = {"new-field": " = 3", "required-field": ""}[case]
    source = once(original, fields, fields + f"\n  priority: number{suffix},")
    source = once(source, "text n.title\n", "text `${n.title} · ${n.priority}`\n")
    if case == "required-field":
        for verb in ("add", "put"):
            make = f"notes.{verb}(Note("
            source = once(source, make, make + "priority=3, ")
    return source


@contextmanager
def stage(path, body):
    original = path.read_bytes()
    if body == original:
        yield
        return
    path.write_bytes(body)
    try:
        yield
    finally:
        assert path.read_bytes() == body
        path.write_bytes(original)


def measure(product, out):
    bundle = Path(product["bundle"]).resolve(strict=True)
    info = plistlib.loads((bundle / "Info.plist").read_bytes())
    binary = Path(product["executable"]).resolve(strict=True)
    assert binary == bundle / info["CFBundleExecutable"]
    assert info["CFBundleIdentifier"] == product["identifier"]
    assert product["executable_bytes"] == binary.stat().st_size
    with (out / "segments.txt").open("w") as log:
        sp.run(["xcrun", "size", "-m", binary.name], cwd=bundle, stdout=log, check=True)
    write(out / "bundle.json", {str(p.relative_to(bundle)): sha(p)
                                for p in sorted(bundle.rglob("*")) if p.is_file()})
    link_map = bundle.parent / "LinkMap.txt"
    if link_map.is_file():
        shutil.copyfile(link_map, out / link_map.name)
    archive(bundle, out)


def pairs(suite, arm):
    if arm != "main":
        yield suite, "defaults", "release"
    yield suite, "plain", "release"
    if suite == "local":
        yield "hello", "plain", "release"
        if arm == "selected":
            for case in ("new-field", "required-field"):
                yield suite, case, "release"
    elif arm == "selected":
        yield suite, "defaults", "development"


def main(suite, arm):
    revision, tree = PINS[arm]
    clean()
    git("fetch", "-q", "origin", revision)
    git("checkout", "-q", "--detach", "FETCH_HEAD")
    clean()
    assert git("log", "-1", "--format=%H %T").decode().split() == [revision, tree]
    d = TEMP / "results" / arm
    d.mkdir(parents=True)
    write(d / "revision.json", dict(revision=revision, tree=tree))
    sp.run(["bun", "install", "--frozen-lockfile"], check=True)
    sp.run(["cargo", "fetch", "--locked"], check=True)
    driver = build_driver(d)
    failures = {}
    for app, case, mode in pairs(suite, arm):
        out = d / f"{app}-{case}-{mode}"
        print(arm, out.name, flush=True)
        out.mkdir()
        path = SOURCES[app]
        body = example(path.read_text(), app, case)
        start = time.monotonic()
        clean()
        try:
            with stage(path, body.encode()):
                shutil.copyfile(path, out / path.name)
                shutil.copyfile(path.with_suffix(".json"), out / "app.json")
                delta = git("diff")
                (out / "fixture.diff").write_bytes(delta)
                receipt = out / "result.json"
                args = [str(driver), app, mode, str(path), str(receipt)]
                write(out / "command.json", args)
                with (out / "build.log").open("w") as log:
                    if app != "hello":
                        sp.run([driver, app, "plan", path, out / "collection.plan"],
                               stdout=log, stderr=sp.STDOUT, check=True)
                    sp.run(args, stdout=log, stderr=sp.STDOUT, check=True)
                reply = json.loads(receipt.read_bytes())
                assert git("diff") == delta
            if case == "defaults" and arm == "peer":
                reason = reply.get("refusal", "")
                assert "field_defaults" in reason and "64" in reason, reply
            else:
                measure(reply["product"], out)
        except Exception as error:
            failures[out.name] = repr(error)
        finally:
            clean()
            assert git("rev-parse", "HEAD").decode().strip() == revision
            write(out / "cost.json", dict(seconds=time.monotonic()-start, free=shutil.disk_usage(ROOT).free))
            write(d / "failures.json", failures)
    if failures:
        raise RuntimeError(list(failures))


if __name__ == "__main__":
    main(*sys.argv[1:])
