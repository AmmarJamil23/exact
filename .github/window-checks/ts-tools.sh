#!/usr/bin/env bash
# Install the two native tools from the repo's getting-started guide.
set -euo pipefail
case "$(uname -sm)" in
    'Darwin arm64') platform=darwin-arm64 ;;
    'Linux x86_64') platform=linux-x64 ;;
    *) echo 'This run needs Apple silicon or Linux x64.' >&2; exit 1 ;;
esac
test "$(bun --version)" = 1.4.5
root="${XDG_CACHE_HOME:-$HOME/.cache}/exact/ts-tools/esbuild-0.28.2-tsc-7.0.2"
mkdir -p "$root"
cd "$root"
test ! -e package.json
echo '{}' > package.json
bun add --ignore-scripts --exact "@esbuild/$platform@0.28.2" "@typescript/typescript-$platform@7.0.2"
cp -R "node_modules/@esbuild/$platform/bin" bin
cp -R "node_modules/@typescript/typescript-$platform/lib" lib
bin/esbuild --version | grep -Fx '0.28.2'
lib/tsc --version | grep -Fx 'Version 7.0.2'
