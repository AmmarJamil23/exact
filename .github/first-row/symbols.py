"""Name the sampled PCs in a fresh release. Verify code bytes before applying these names."""
import hashlib, json, os, re, subprocess as sp, zipfile
from pathlib import Path

def sha(file):
    return hashlib.sha256(file.read_bytes()).hexdigest()


def sampled(archive, arm):
    points = set()
    files = {}
    with zipfile.ZipFile(archive) as z:
        for i in (8, 9):
            for kind in ("icons", "boxes"):
                key = f"{i}-{arm}/sample-fortnight-{kind}-80/sample.txt"
                raw = z.read(key)
                files[key] = hashlib.sha256(raw).hexdigest()
                before, images = raw.decode().split("Binary Images:\n")
                app, = [s for s in images.splitlines() if s.endswith("/First Visit.app/First Visit")]
                base = int(app.split()[0], 16)
                for line in before.split("Total number in stack")[0].splitlines():
                    if "(in First Visit)" not in line:
                        continue
                    pcs = re.findall(r"0x[a-f0-9]+", line.split(" [")[-1])
                    assert pcs and all(int(pc,16) >= base for pc in pcs), line
                    points.update(int(pc,16)-base for pc in pcs)
    return sorted(points), files


def uuid(path):
    info = sp.check_output(["xcrun", "dwarfdump", "--uuid", path], text=True)
    match = re.fullmatch(r"UUID: ([\w-]+) \(arm64\) .+", info.strip())
    assert match, info
    return match[1]


def main():
    arm = os.environ["ARM"]
    root = Path(os.environ["RUNNER_TEMP"]).resolve()
    folder = root / "results"
    archive = root / "samples.zip"
    assert sha(archive) == "a58cf4fe9d1f9ed13d0f08d5a2b1b8c36adf95665b3dec49533e639691c48059"
    app = Path(json.loads((folder/"build.json").read_bytes())["path"]).resolve(strict=True)
    dsym = app.with_suffix(".dSYM")
    assert root in app.parents
    binary = app / "First Visit"
    dwarf = dsym / "Contents/Resources/DWARF/First Visit"
    content = uuid(binary)
    assert content == uuid(dwarf)
    previous = json.loads((folder/"bundle.json").read_bytes())
    assert content in previous["uuid"] and sha(binary) == previous["files"][binary.name]
    sp.run(["ditto", "-c", "-k", "--keepParent", dsym, folder/"symbols.zip"], check=True)
    pcs, facts = sampled(archive, arm)
    command = ["xcrun", "atos", "-o", str(dwarf), "-arch", "arm64", "-l", "0x100000000"]
    lines = [hex(0x100000000 + p) for p in pcs]
    words = sp.check_output(command, input="\n".join(lines)+"\n", text=True, timeout=120).splitlines()
    assert len(words) == len(pcs) and any(s not in lines for s in words)
    receipt = dict(samples=facts, raw=sha(archive), command=command, uuid=content,
                   dsym=sha(dwarf), executable=sha(binary), input=lines,
                   names=dict(zip(map(hex,pcs), words)))
    (folder/"pc-candidates.json").write_text(json.dumps(receipt))


if __name__ == "__main__":
    main()
