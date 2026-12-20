#!/bin/bash
# Both arms get a fresh checkout, rust target and authored app at the same path.
set -euo pipefail
exec </dev/null
method="$RUNNER_TEMP/glass"
app="$RUNNER_TEMP/save"
result="$RUNNER_TEMP/results"
checkout="$RUNNER_TEMP/untapped"
id=org.example.glassvisit
mkdir "$result"
cp "$RUNNER_TEMP/host.txt" "$result/"
git log -1 --format='%H %T %s' "$GITHUB_SHA" >"$result/recipe"


export EXACT_SIM
EXACT_SIM=$(xcrun simctl create "Save $GITHUB_RUN_ID" com.apple.CoreSimulator.SimDeviceType.iPhone-17-Pro \
    com.apple.CoreSimulator.SimRuntime.iOS-27-2)
trap 'xcrun simctl delete "$EXACT_SIM"' EXIT

sign_untapped_screen() (
    cd "$checkout"
    test "$(git log -1 --format='%H %T')" = "$commit $tree"
    test -z "$(git status --porcelain --ignored)"
    export EXACT="$PWD" EXACT_FEEDBACK=0 CARGO_TARGET_DIR="$PWD/target"
    mkdir "$out"
    git log -1 --format='%H %T %s' >"$out/input"
    df -h . >"$out/space"
    bun install --frozen-lockfile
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
    (
        cd "$app"
        cp app.{contract,json,ts} "$out/"
        bun "$EXACT/scripts/exact.mjs" setup --check --platform ios >"$out/setup" 2>&1
        python3 "$method/bundle.py" before "$out" "$id" "$EXACT_SIM"
        bun exact.mjs ios --release --no-install --json >"$out/build.json" 2>"$out/build.log"
        python3 "$method/bundle.py" retain "$out" "$id" "$EXACT_SIM"
    )

    product=$(jq -r '.path' "$out/build.json")
    cmp "$out/app.contract" "$method/screen2.contract"
    jq -e '.orientation == "any"' "$out/app.json"
    python3 "$method/rotation.py" "$product" "$id" >"$out/rotation.json"
    test -z "$(git status --porcelain)"
)

order=()
while read -r row arm commit tree <&3; do
    test "$row" = two && [[ $arm == base || $arm == fix ]] || exit 2
    kept="$RUNNER_TEMP/signed-$arm"
    test ! -e "$checkout" && test ! -e "$app" && mkdir "$kept" || exit 1
    out="$result/$arm"
    git worktree add -q --detach "$checkout" "$commit"
    sign_untapped_screen
    git worktree move "$checkout" "$kept/source"
    mv "$app" "$kept/app"
    order+=("$arm")
done 3<"$method/pairs.tsv"
test "${order[*]}" = 'base fix'
for file in app.contract app.json app.ts; do cmp "$result/base/$file" "$result/fix/$file"; done
test "$(jq .executable "$result/base/rotation.json")" != "$(jq .executable "$result/fix/rotation.json")"
