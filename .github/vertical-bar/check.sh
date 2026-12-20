#!/bin/bash
# build product mode, or visit product mode
set -euo pipefail
cd "$GITHUB_WORKSPACE"
driver="$RUNNER_TEMP/driver"
step=$1 product=$2 mode=$3
case "$mode" in disabled|automatic) ;; *) exit 2 ;; esac
case "$product" in base|fix) ;; *) exit 2 ;; esac
id=org.example.notebook
tag=$product-$mode
d="$RUNNER_TEMP/results/$tag"
mkdir -p "$d"
test ! -f "$d/product.txt"
expected=$(grep "^$product " "$driver/pins")
if [[ $step == visit ]]; then
  compiled="$RUNNER_TEMP/compiled/compiled-$tag"
  cmp "$d/../driver.txt" "$compiled/driver.txt"
  test "$(cat "$compiled/product.txt")" = "$expected $mode"
  cp "$compiled"/{product.txt,build.json,bundle.json,app.tar.gz} "$d"
  checkout=$(grep '^base ' "$driver/pins")
else
  printf '%s\n' "$expected $mode" >"$d/product.txt"
  cp "$RUNNER_TEMP/results/driver.txt" "$d/"
  checkout=$expected
fi
read -r _ pin tree <<<"$checkout"
git fetch -q origin "$pin"
git checkout --quiet --detach "$pin"
test "$(git rev-parse HEAD)" = "$pin"
test "$(git rev-parse 'HEAD^{tree}')" = "$tree"
test -z "$(git status --porcelain)"
test "$(bun --version)" = 1.4.2
{ git log -1 --format='%H %T'; uname -m; sw_vers; xcodebuild -version; } >"$d/host.txt"
export EXACT="$PWD" EXACT_FEEDBACK=0
bun install --frozen-lockfile
out=$d

# The build of iOS 27.2 for iPhone19,4 has its own runtime identifier.
sim=$(xcrun simctl create "First note $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-Duo \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2-iPhone19-4)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
cleanup() { xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"; }
trap cleanup EXIT
echo "$sim" >"$out/device.txt"
xcrun simctl list -j runtimes >"$out/runtimes.json"
export EXACT_SIM="$sim"


if [[ $step == visit ]]; then
  xcrun simctl boot "$sim"
  xcrun simctl bootstatus "$sim"
  python3 "$driver/bundle.py" install "$d" "$id" "$sim"
  # Keep the signed archive in the build artifact only.
  cmp "$d/app.tar.gz" "$compiled/app.tar.gz" && unlink "$d/app.tar.gz"
  bun "$driver/note.mjs" "$sim" "$id" "$d"
  test -z "$(git status --porcelain)"
  exit 0
fi

test "$step" = build
app="$RUNNER_TEMP/notebook"
if [[ $mode == disabled ]]; then
  rustup toolchain install 1.100.1 --profile minimal --no-self-update \
    --target wasm32-unknown-unknown --target aarch64-apple-ios-sim --component rustfmt --component clippy --component llvm-tools
  bash "$driver/native-tools.sh"
  test ! -e "$app"
  bun "$EXACT/scripts/exact.mjs" new "$app"
  cp "$app/app.json" "$RUNNER_TEMP/template.json"
fi
cd "$app"
cp "$RUNNER_TEMP/template.json" app.json
cp "$driver/app.ts" .
python3 - "$mode" "$driver/first.contract" <<'PY'
import json, sys
from pathlib import Path
mode = sys.argv[1]
m = json.loads(Path('app.json').read_bytes())
m.update(deploy={'store': {'ios': '0'}})
m['id'] = m['app']['id'] = 'org.example.notebook'
Path('app.json').write_text(json.dumps(m))
source = Path(sys.argv[2]).read_text()
assert source.count('navigationVerticalBar="disabled"') == 1
Path('app.contract').write_text(source.replace('navigationVerticalBar="disabled"', f'navigationVerticalBar="{mode}"'))
PY
cp app.{contract,json,ts} "$d"
bun "$EXACT/scripts/exact.mjs" setup --check --platform ios 2>&1 | tee "$d/prerequisites.txt"
python3 "$driver/bundle.py" before "$d" "$id" "$sim"
{ bun exact.mjs ios --release --no-install --json >"$d/build.json"; } 2>&1 | tee "$d/build.log" >&2
python3 "$driver/bundle.py" retain "$d" "$id" "$sim"
cd "$EXACT"
test -z "$(git status --porcelain)"
