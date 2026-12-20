#!/bin/bash
# Build each pair at the same absolute path with the signed release tools.
set -euo pipefail
exec </dev/null
series=$1
case $series in
    reported|two) version=2 ;;
    main) version=3 ;;
    *) exit 2 ;;
esac
method="$RUNNER_TEMP/glass"
app="$RUNNER_TEMP/save"
result="$RUNNER_TEMP/results"
export EXACT="$PWD" EXACT_FEEDBACK=0
id=org.example.glassvisit
mkdir "$result"
cp "$RUNNER_TEMP/host.txt" "$result/"
git log -1 --format='%H %T %s' "$GITHUB_SHA" >"$result/recipe"

if (( version == 2 )); then
    export EXACT_SIM
    EXACT_SIM=$(xcrun simctl create "Save $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro \
        com.apple.CoreSimulator.SimRuntime.iOS-27-2)
    trap 'xcrun simctl delete "$EXACT_SIM"' EXIT
fi

order=()
while read -r row arm commit tree <&3; do
    [[ $row == "$series" ]] || continue
    test -z "$(git status --porcelain)"
    git fetch -q origin "$commit"
    git checkout -q --detach FETCH_HEAD
    test "$(git log -1 --format='%H %T')" = "$commit $tree"
    out="$result/$arm"
    mkdir "$out"
    git log -1 --format='%H %T %s' >"$out/input"
    df -h . >"$out/space"
    if (( version == 2 )); then
        bun install --frozen-lockfile
        if [[ $arm == base ]]; then
            bash "$method/native-tools.sh"
            bun scripts/exact.mjs new "$app"
            cp "$method/screen2.contract" "$app/app.contract"
            cp "$method/app.ts" "$app"
            python3 - "$app/app.json" "$id" <<'PY'
import json,sys
from pathlib import Path
p=Path(sys.argv[1])
config=json.loads(p.read_bytes())
identity=dict(id=sys.argv[2],name="FirstSave")
config.update(**identity,app=identity,orientation="any",deploy={"store":{"ios":"0"}})
p.write_text(json.dumps(config)+"\n")
PY
            APP="$app" bun --no-install -e '
              import {namePlatform} from "./scripts/app-shells.mjs";
              import assert from "node:assert/strict";
              assert.deepEqual(namePlatform(Bun.env.APP,"ios"),["host.ios"]);'
        fi
        (
            cd "$app"
            cp app.{contract,json,ts} "$out/"
            bun "$EXACT/scripts/exact.mjs" setup --check --platform ios >"$out/setup" 2>&1
            python3 "$method/bundle.py" before "$out" "$id" "$EXACT_SIM"
            bun exact.mjs ios --release --no-install --json >"$out/build.json" 2>"$out/build.log"
            python3 "$method/bundle.py" retain "$out" "$id" "$EXACT_SIM"
        )
        product=$(jq -r '.path' "$out/build.json")
    else
        if [[ $arm == base ]]; then
            bash "$method/ts-tools.sh"
            mkdir "$app"
            cp "$method/screen3.contract" "$app/app.contract"
            cp "$method/manifest3.json" "$app/app.json"
            cargo fetch --locked
        fi
        cargo build --locked --offline -p exact-apple-tool
        PYTHONPATH="$method/phone" python3 -c 'import build,pathlib,sys;build.build(*map(pathlib.Path,sys.argv[1:]))' "$app" "$out"
        product=$(jq -r '.result.bundle' "$out/product.json")
    fi
    cmp "$out/app.json" "$app/app.json"
    cmp "$out/app.contract" "$method/screen$version.contract"
    jq -e '.orientation == "any"' "$out/app.json"
    python3 "$method/rotation.py" "$product" "$id" >"$out/rotation.json"
    test "$(git log -1 --format='%H %T')" = "$commit $tree"
    test -z "$(git status --porcelain)"
    order+=("$arm")
done 3<"$method/pairs.tsv"
test "${order[*]}" = 'base fix'
for file in app.contract app.json; do cmp "$result/base/$file" "$result/fix/$file"; done
if (( version == 2 )); then cmp "$result/base/app.ts" "$result/fix/app.ts"; fi
test "$(jq .executable "$result/base/rotation.json")" != "$(jq .executable "$result/fix/rotation.json")"
