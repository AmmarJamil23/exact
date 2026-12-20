#!/bin/bash
set -euo pipefail
cd "$GITHUB_WORKSPACE"
out="$RUNNER_TEMP/results"
pin=${1:?}
git fetch -q origin "$pin"
git checkout --quiet --detach "$pin"
test "$(git rev-parse 'HEAD^{tree}')" = "${2:?}"
test -z "$(git status --porcelain)"
test "$(bun --version)" = 1.4.2
{ git log -1 --format='%H %T'; uname -m; sw_vers; xcodebuild -version; } >"$out/host.txt"

# The build of iOS 27.2 for iPhone19,4 has its own runtime identifier.
sim=$(xcrun simctl create "First note $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-Duo \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2-iPhone19-4)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
cleanup() { xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"; }
trap cleanup EXIT
echo "$sim" >"$out/device.txt"
xcrun simctl list -j runtimes >"$out/runtimes.json"
xcrun simctl boot "$sim"

rustup toolchain install 1.100.1 --profile minimal --no-self-update \
  --target wasm32-unknown-unknown --target aarch64-apple-ios-sim --component rustfmt --component clippy --component llvm-tools
export EXACT="$PWD" EXACT_FEEDBACK=0
bun install --frozen-lockfile
driver="$RUNNER_TEMP/driver"
bash "$driver/native-tools.sh"
xcrun simctl bootstatus "$sim"

for mode in disabled automatic; do
  d="$out/$mode"
  app="$RUNNER_TEMP/notebook-$mode"
  mkdir "$d"
  test ! -e "$app"
  bun "$EXACT/scripts/exact.mjs" new "$app"
  cd "$app"
  rm app.ts
  python3 - "$mode" "$driver/first.contract" <<'PY'
import json, sys
from pathlib import Path
mode = sys.argv[1]
m = json.loads(Path('app.json').read_bytes())
m.update(deploy={'store': {'ios': '0'}})
m['id'] = m['app']['id'] = 'org.example.notebook.' + mode
Path('app.json').write_text(json.dumps(m))
source = Path(sys.argv[2]).read_text()
assert source.count('navigationVerticalBar="disabled"') == 1
Path('app.contract').write_text(source.replace('="disabled"', f'="{mode}"'))
PY
  cp app.{contract,json} "$d"
  bun "$EXACT/scripts/exact.mjs" setup --check --platform ios >"$d/prerequisites.txt" 2>&1
  bun exact.mjs ios --release --sim "$sim" --json >"$d/build.json" 2>"$d/build.log" ||
    { tail -c 2500 "$d/build.log"; exit 1; }
  id=org.example.notebook.$mode
  bundle=$(xcrun simctl get_app_container "$sim" "$id" app)
  codesign --verify --strict "$bundle"
  ditto -c -k --keepParent "$bundle" "$d/app.zip"
  bun "$driver/note.mjs" "$sim" "$id" "$d"
  cd "$EXACT"
  test -z "$(git status --porcelain)"
done
