#!/bin/bash
# Run the repo gate on the product tree. Keep every verdict, including cold misses.
set -euo pipefail
: "${RUNNER_TEMP:?}" "${GITHUB_ACTIONS:?}"
test "$GITHUB_ACTIONS" = true
receipts="$RUNNER_TEMP/receipts"
mkdir -p "$receipts"

area=$(mktemp -d "$RUNNER_TEMP/review.XXXXXXXX")
cd "$area"
df -h . >"$receipts/space-before.txt"
resource=$(swiftc -print-target-info | jq -er .paths.runtimeResourcePath)
tools=$(realpath "$resource/../../bin")
if [[ ! -x "$tools/swift-demangle" ]]; then
    ls -1 "$tools" >"$receipts/swift-tools.txt"
    exit 1
fi
export PATH="$tools:$PATH"
export CARGO_HOME="$PWD/cargo" BUN_INSTALL_CACHE_DIR="$PWD/bun-cache"
export EXACT3_GATE_CACHE="$PWD/gate-cache"
# Linux has the Swift demangler. Refuse requests for any other Xcode tool.
mkdir demangler
export EXACT_APPLE_TOOLS="$PWD/demangler"
cat >demangler/xcrun <<'SH'
#!/bin/sh
[ "${1:-}" = swift-demangle ] || exit 127
shift; exec swift-demangle "$@"
SH
chmod +x demangler/xcrun
# shellcheck disable=SC2016 # A mangled Swift name begins with a literal dollar sign.
printf '%s\n' '$sSiN' | demangler/xcrun swift-demangle --compact | grep -Fx 'type metadata for Swift.Int'

export JAVA_HOME=$JAVA_HOME_21_X64
export ANDROID_NDK_HOME="$ANDROID_HOME/ndk/27.1.12297006"
export R8_JAR="$ANDROID_HOME/build-tools/37.0.0/lib/d8.jar"
export PATH="$JAVA_HOME/bin:$PATH"
kotlin=$(realpath "$(command -v kotlinc)")
KOTLIN_HOME=$(dirname "$(dirname "$kotlin")")
export KOTLIN_HOME
export EXACT_SPIRV_VAL=/usr/bin/spirv-val
test -f "$KOTLIN_HOME/lib/kotlin-stdlib.jar"
test -f "$ANDROID_NDK_HOME/source.properties"

git clone -q --no-checkout --filter=blob:none --single-branch --no-tags https://github.com/expo/exact.git
cd exact
git fetch -q origin "$PRODUCT"
git checkout -q --detach FETCH_HEAD
test "$(git log -1 --format='%H %T')" = "$PRODUCT $PRODUCT_TREE"
test "$(git rev-parse "$BASE^{tree}")" = "$BASE_TREE"
git log -1 --format='%H %T %P' >"$receipts/product.txt"
git diff --check "$BASE"
{
    uname -sm
    nproc
    bun --version
    swiftc --version
    swift-demangle --version
    kotlinc -version
    javac -version
    rustc -Vv
    "$EXACT_SPIRV_VAL" --version
    sha256sum "$EXACT_APPLE_TOOLS/xcrun" "$R8_JAR"
    cat "$ANDROID_NDK_HOME/source.properties"
} >"$receipts/tools.txt" 2>&1
bun install --frozen-lockfile
cargo fetch --locked

gate() {
    local prefix="$receipts/$1" code=0
    shift
    test -z "$(git status --porcelain)"
    scripts/gate --base "$BASE" "$@" >"$prefix.json" 2>"$prefix.log" || code=$?
    echo "$code" >"$prefix.exit"
    df -h . >"$prefix.space"
    test "$(git log -1 --format='%H %T')" = "$PRODUCT $PRODUCT_TREE"
    test -z "$(git status --porcelain)"
    jq -r '[.passed,.wall_ms,.cost.units_run,.cost.units_reused] | @tsv' "$prefix.json"
}
gate cold
if [[ $(cat "$receipts/cold.exit") != 0 ]]; then
    gate longer --budget-ms 3600000 --build-budget-ms 3600000
fi
gate warm
test "$(cat "$receipts/warm.exit")" -eq 0
jq -e '.passed == true and ([.failures[],.not_started[]] | length == 0)' "$receipts/warm.json"
