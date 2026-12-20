#!/bin/bash
set -euo pipefail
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
{ git log -1 --format='%H %T'; uname -m; sw_vers; xcodebuild -version; bun --version; } >"$out/host.txt"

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

saved="$RUNNER_TEMP/saved"
(cd "$saved" && shasum -a256 -c "$driver/product.sha256")
cmp "$saved/inputs.sha256" "$driver/inputs.sha256"
cmp "$saved/bundle.json" "$saved/installed.json"
cp "$saved/bundle.json" "$out"
cp "$driver/product.sha256" "$out"
archive="$saved/app.zip"
ditto -x -k "$archive" "$RUNNER_TEMP/product"
python3 - "$saved/build.json" "$RUNNER_TEMP/product" >"$out/build.json" <<'PY'
import json, sys
from pathlib import Path
build = json.load(open(sys.argv[1]))
(app,) = Path(sys.argv[2]).iterdir()
assert app.name == Path(build["path"]).name and not app.is_symlink()
build["path"] = str(app)
print(json.dumps(build))
PY
id=org.example.rowvisit
xcrun simctl boot "$sim"
xcrun simctl bootstatus "$sim"
xcrun simctl list -j devices | python3 -c 'import json,sys;print(json.dumps({r:d for r,ds in json.load(sys.stdin)["devices"].items() for d in ds if d["udid"]==sys.argv[1]}))' "$sim" >"$out/sim.json"
python3 "$driver/bundle.py" install "$out" "$id" "$sim"
test -z "$(git -C "$EXACT" status --porcelain)"
bun "$driver/visit.mjs" "$sim" "$out"
