#!/bin/bash
set -euo pipefail
[[ $PAIR_INDEX =~ ^[0-5]$ ]]
cd "$GITHUB_WORKSPACE"
out="$RUNNER_TEMP/results"
pin=6c5aa5ea7ce7436deecdc363df92dac5e390a3f2
tree=25d121d55df3fdd4d08cc7f19e3c199d80156479
git fetch -q origin tag exact2-final
test "$(git rev-parse 'exact2-final^{commit}')" = "$pin"
git checkout --quiet --detach "$pin"
test "$(git rev-parse 'HEAD^{tree}')" = "$tree"
test -z "$(git status --porcelain)"
test "$(bun --version)" = 1.4.2
{ git log -1 --format='%H %T'; uname -m; sysctl machdep.cpu.brand_string hw.ncpu; sw_vers; xcodebuild -version; bun --version; } >"$out/host.txt"

export EXACT="$PWD" EXACT_FEEDBACK=0
bun install --frozen-lockfile
driver="$RUNNER_TEMP/driver"
app="$RUNNER_TEMP/row-visit"
test ! -e "$app"
bun scripts/exact.mjs new "$app"
cd "$app"
cp -R "$driver/inputs/." .
cp "$driver/inputs.sha256" "$out/"
shasum -a256 -c "$driver/inputs.sha256"

sim=$(xcrun simctl create "First visit $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-18-Pro \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
cleanup() { xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"; }
trap cleanup EXIT
export EXACT_SIM="$sim"

cd "$RUNNER_TEMP"
bun "$driver/orders.mjs" >"$out/both-visits.json"
echo "$PAIR_INDEX" >"$out/pair.txt"
for arm in tag pair; do
  saved="$RUNNER_TEMP/signed/$arm"
  dest="$out/$arm/product"
  manifest="$driver/verified.sha256"
  if [[ $arm == pair ]]; then manifest="$driver/with-pair.sha256"; fi
  ( cd "$saved" && shasum -a256 -c "$manifest" )
  cmp "$saved/inputs.sha256" "$driver/inputs.sha256"
  mkdir "$out/$arm" "$dest"
  cp "$manifest" "$dest/verified.sha256"
  cp "$saved/"{driver.txt,host.txt,bundle.json,symbols.json} "$dest/"
  ditto -x -k "$saved/app.zip" "$saved/product"
  python3 - "$saved" "$dest" <<'PY'
import json,sys
from pathlib import Path
root = Path(sys.argv[1])
from driver.installed import inventory, write
product, = (root / "product").iterdir()
built = json.loads((root / "build.json").read_bytes())
assert not product.is_symlink() and Path(built["path"]).name == product.name
manifest = inventory(product, "org.example.rowvisit")
assert manifest == json.loads((root / "bundle.json").read_bytes())
assert manifest["uuid"].split()[1] == json.loads((root / "symbols.json").read_bytes())["uuid"]
write(Path(sys.argv[2]) / "build.json", {**built, "path": str(product)})
PY
done
cd "$app"
xcrun simctl bootstatus "$sim" -b 2>&1 | tee "$out/boot.log"
xcrun simctl list -j devices | python3 -c 'import json,sys;print(json.dumps({r:d for r,ds in json.load(sys.stdin)["devices"].items() for d in ds if d["udid"]==sys.argv[1]}))' "$sim" >"$out/sim.json"
test -z "$(git -C "$EXACT" status --porcelain)"
# Keep the longer timeout and failure log in a copy of the phone driver.
export TRAIN_TOUCH_DRIVER="$EXACT/host/apple/compare-startup.mjs"
python3 - "$TRAIN_TOUCH_DRIVER" >"$out/startup.diff" <<'PY'
from pathlib import Path
import difflib,sys
dest = Path(sys.argv[1])
source = dest.with_name("touches.mjs")
original = longer = source.read_text()
for needle in ("exited]), 30000, () => 'timeout');", "no hello in 30 s"):
    if original.count(needle) != 1:
        raise ValueError("Wrong startup code")
    longer = longer.replace(needle, needle.replace("30", "180"))
needle = "if (!first?.x) throw new Error(runnerStartFailure"
if longer.count(needle) != 1:
    raise ValueError("Wrong failure path")
script = 'process.env.RUNNER_TEMP + "/driver/no-hello.py", udid, String(child.pid)'
probe = f'spawnSync("python3", [{script}], {{ timeout: 60000, stdio: "inherit" }});'
longer = longer.replace(needle, f"if (first === 'timeout') {probe}\n      {needle}")
with dest.open("x") as f:
    f.write(longer)
sys.stdout.writelines(difflib.unified_diff(original.splitlines(True), longer.splitlines(True), source.name, dest.name))
PY
shasum -a256 "$TRAIN_TOUCH_DRIVER" >"$out/startup.sha256"
bun "$driver/experiment.mjs" "$sim" "$out" "$PAIR_INDEX"
shasum -a256 -c "$out/startup.sha256"
unlink "$TRAIN_TOUCH_DRIVER"
test -z "$(git -C "$EXACT" status --porcelain)"
