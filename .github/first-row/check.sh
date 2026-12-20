#!/bin/bash
set -euo pipefail
cd "$GITHUB_WORKSPACE"
out="$RUNNER_TEMP/results"
base=6c5aa5ea7ce7436deecdc363df92dac5e390a3f2
git fetch -q origin tag exact2-final
test "$(git rev-parse 'exact2-final^{commit}')" = "$base"
case "$ARM" in
  stock)
    pin=$base
    tree=25d121d55df3fdd4d08cc7f19e3c199d80156479 ;;
  lookup)
    pin=cc4f76b902e21420f36b3a85f1b221b8c2171ef1
    tree=001f84185d47875a150a1956b2fc2335ce86bc78
    test "$(git rev-parse "$pin^")" = "$base" ;;
  *) exit 2 ;;
esac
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
cp -R "$driver/inputs/." .
cp "$driver/inputs.sha256" "$out/"
shasum -a256 -c "$driver/inputs.sha256"

sim=$(xcrun simctl create "First visit $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-18-Pro \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
cleanup() { xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"; }
trap cleanup EXIT
export EXACT_SIM="$sim"
# Install the host tools used to generate the native crate, and the target's offline inputs.
if bun "$EXACT/scripts/exact.mjs" setup --check --platform ios >"$out/prerequisites.txt" 2>&1; then
  echo 0 >"$out/prerequisites.exit"
else
  echo "$?" >"$out/prerequisites.exit"
fi
bash "$driver/native-tools.sh"
bun "$EXACT/scripts/exact.mjs" setup --check --platform ios 2>&1 | tee "$out/ready.txt"
id=org.example.rowvisit
python3 "$driver/bundle.py" before "$out" "$id" "$sim"
bun exact.mjs ios --release --no-install --json >"$out/build.json" 2>"$out/build.log" ||
  { tail -c 2500 "$out/build.log"; exit 1; }
python3 "$driver/bundle.py" retain "$out" "$id" "$sim"
test -z "$(git -C "$EXACT" status --porcelain)"
python3 "$driver/symbols.py"
