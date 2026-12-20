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

rustup toolchain install 1.100.1 --profile minimal --no-self-update \
  --target wasm32-unknown-unknown --target aarch64-apple-ios-sim --component rustfmt --component clippy --component llvm-tools
rustc -Vv >>"$out/host.txt"
export EXACT="$PWD" EXACT_FEEDBACK=0
bun install --frozen-lockfile
driver="$RUNNER_TEMP/driver"
app="$RUNNER_TEMP/row-visit"
test ! -e "$app"
bun scripts/exact.mjs new "$app"
cd "$app"
rm app.ts
cp -R "$driver/inputs/." .
cp "$driver/inputs.sha256" "$out/"
shasum -a256 -c "$driver/inputs.sha256"

sim=$(xcrun simctl create "First visit $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-18-Pro \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
cleanup() { xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"; }
trap cleanup EXIT
xcrun simctl boot "$sim"
xcrun simctl bootstatus "$sim"
xcrun simctl list -j devices | python3 -c 'import json,sys;print(json.dumps({r:d for r,ds in json.load(sys.stdin)["devices"].items() for d in ds if d["udid"]==sys.argv[1]}))' "$sim" >"$out/sim.json"
# Install the host tools used to generate the native crate, and the target's offline inputs.
if bun "$EXACT/scripts/exact.mjs" setup --check --platform ios >"$out/prerequisites.txt" 2>&1; then
  echo 0 >"$out/prerequisites.exit"
else
  echo "$?" >"$out/prerequisites.exit"
fi
bash "$driver/native-tools.sh"
bun "$EXACT/scripts/exact.mjs" setup --check --platform ios 2>&1 | tee "$out/ready.txt"
bun exact.mjs ios --release --sim "$sim" --json >"$out/build.json" 2>"$out/build.log" ||
  { tail -c 2500 "$out/build.log"; exit 1; }
bundle=$(xcrun simctl get_app_container "$sim" org.example.rowvisit app)
exe=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$bundle/Info.plist")
{ codesign -dv "$bundle"; shasum -a256 "$bundle/$exe"; dwarfdump --uuid "$bundle/$exe"; } &>"$out/installed.txt"
ditto -c -k --keepParent "$bundle" "$out/installed.zip"
test -z "$(git -C "$EXACT" status --porcelain)"
bun "$driver/visit.mjs" "$sim" "$out"
