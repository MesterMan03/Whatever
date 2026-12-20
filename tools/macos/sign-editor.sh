#!/bin/bash
# Sign nested code first. The bundle signature covers the main executable.
set -euo pipefail
app=${1:?Expected the path to Whatever Editor.app}
bin="$app/Contents/MacOS"
entitlements="$(dirname "$0")/Editor.entitlements"
case "${2:-}" in
  # Ad hoc code has no Team ID for hardened runtime library validation.
  --local) signing=(--sign - --timestamp=none) ;;
  --release) signing=(--sign "${3:?Missing signing identity}" --keychain "${4:?Missing keychain}" --timestamp --options runtime) ;;
  *) echo "Choose --local or --release" >&2; exit 1 ;;
esac
sign() {
  codesign --force "${signing[@]}" "$@"
}
for lib in "$bin"/*.dylib; do
  sign "$lib"
done
sign "$bin/whatever-launcher"
sign --entitlements "$entitlements" "$bin/wmod"
sign --entitlements "$entitlements" "$bin/Whatever"
sign --entitlements "$entitlements" "$app"
codesign --verify --deep --strict --verbose=2 "$app"
