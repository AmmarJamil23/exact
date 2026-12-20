#!/bin/bash
# Visit one signed Notebook on a new, closed Duo.
set -euo pipefail
cd "$GITHUB_WORKSPACE"
driver="$RUNNER_TEMP/driver"
product=$1 mode=$2
case "$mode" in disabled|automatic) ;; *) exit 2 ;; esac
case "$product" in base|fix) ;; *) exit 2 ;; esac
id=org.example.notebook
tag=$product-$mode
d="$RUNNER_TEMP/results/$tag"
mkdir "$d"
expected=$(grep "^$product " "$driver/pins")
unzip -q "$RUNNER_TEMP/$tag.zip" app.contract app.json app.ts product.txt driver.txt \
  build.json bundle.json app.tar.gz -d "$d"
cmp "$driver/app.ts" "$d/app.ts"
sed "s/navigationVerticalBar=\"disabled\"/navigationVerticalBar=\"$mode\"/" "$driver/first.contract" | cmp - "$d/app.contract"
echo "ff4129320594fafd4493458758795df89fe185e5c75a2c32ea0c4360eea601fc  $d/app.json" | shasum -a256 -c
test "$(cat "$d/product.txt")" = "$expected $mode"
case "$mode" in
  disabled) recipe=4c1e4a8a7f3e2f9cd467ee4fb16bb75d01233652 ;;
  automatic) recipe=00e0da5ebd5c7fec687f2e1fefcbb93a3b44b2f0 ;;
esac
git log -1 --format='%H %T %s' "$recipe" | cmp - "$d/driver.txt"

out=$d
# The build of iOS 27.2 for iPhone19,4 has its own runtime identifier.
sim=$(xcrun simctl create "First note $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-Duo \
  com.apple.CoreSimulator.SimRuntime.iOS-27-2-iPhone19-4)
[[ $sim =~ ^[[:xdigit:]-]{36}$ ]]
trap 'xcrun simctl shutdown "$sim" || true; xcrun simctl delete "$sim"' EXIT
echo "$sim" >"$out/device.txt"
xcrun simctl list -j runtimes >"$out/runtimes.json"
export EXACT_SIM="$sim"

xcrun simctl bootstatus "$sim" -b >"$d/boot.log"
python3 "$driver/bundle.py" install "$d" "$id" "$sim"
unlink "$d/app.tar.gz"
status=0
bun "$driver/note.mjs" "$sim" "$id" "$d" || status=$?
installed=$(xcrun simctl get_app_container "$sim" "$id" app)
(cd "$driver" && python3 - "$installed" "$id" "$d" <<'PY'
import sys
from pathlib import Path
from bundle import inventory, write
write(Path(sys.argv[3]) / "after.json", inventory(Path(sys.argv[1]), sys.argv[2]))
PY
)
cmp "$d/installed.json" "$d/after.json"
exit "$status"
