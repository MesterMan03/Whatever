#!/bin/bash
# Called only by the release workflow on a fresh macOS runner.
set -euo pipefail
umask 077
archive=${1:?Expected the tested editor ZIP}
output=${2:?Expected the output ZIP}
: "${MACOS_CERTIFICATE_P12_BASE64:?Missing Developer ID Application certificate}"
: "${MACOS_CERTIFICATE_PASSWORD:?Missing certificate password}"
: "${APPLE_API_KEY_P8_BASE64:?Missing App Store Connect team API private key}"
: "${APPLE_API_KEY_ID:?Missing API key ID}"
: "${APPLE_API_ISSUER_ID:?Missing API issuer ID}"
[[ ! -e "$output" ]] || { echo "Output already exists" >&2; exit 1; }
work=$(mktemp -d "${RUNNER_TEMP:?}/whatever-sign.XXXXXXXX")
keychain="$work/signing.keychain-db"
cleanup() {
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

ditto -x -k "$archive" "$work/input"
app="$work/input/Whatever Editor.app"
codesign --verify --deep --strict "$app"
plist="$app/Contents/Info.plist"
test "$(plutil -extract CFBundleIdentifier raw "$plist")" = engine.whatever.editor
test "v$(plutil -extract CFBundleShortVersionString raw "$plist")" = "${RELEASE_TAG:?}"

# Use an isolated signing identity, never the default login keychain.
password=$(openssl rand -hex 32)
security create-keychain -p "$password" "$keychain"
security set-keychain-settings -lut 3600 "$keychain"
security unlock-keychain -p "$password" "$keychain"
printf '%s' "$MACOS_CERTIFICATE_P12_BASE64" | base64 -D > "$work/editor.p12"
security import "$work/editor.p12" -k "$keychain" -P "$MACOS_CERTIFICATE_PASSWORD" -f pkcs12 -T /usr/bin/codesign
unset MACOS_CERTIFICATE_PASSWORD MACOS_CERTIFICATE_P12_BASE64
security set-key-partition-list -S apple-tool:,apple:,codesign: -s -k "$password" "$keychain" >/dev/null
identity=$(security find-identity -v -p codesigning "$keychain" |
  awk '/"Developer ID Application: / { print $2 }')
if [[ ! "$identity" =~ ^[0-9A-Fa-f]{40}$ ]]; then
  echo "Expected exactly one valid Developer ID Application identity in the P12" >&2
  exit 1
fi
bash "$(dirname "$0")/sign-editor.sh" "$app" --release "$identity" "$keychain"
security delete-keychain "$keychain"
rm -f "$work/editor.p12"

# Notarize a temporary ZIP, then attach the ticket to the app before shipping it.
ditto -c -k --sequesterRsrc --keepParent "$app" "$work/submission.zip"
printf '%s' "$APPLE_API_KEY_P8_BASE64" | base64 -D > "$work/AuthKey.p8"
unset APPLE_API_KEY_P8_BASE64
auth=(--key "$work/AuthKey.p8" --key-id "$APPLE_API_KEY_ID" --issuer "$APPLE_API_ISSUER_ID")
result="$work/result.json"
if ! xcrun notarytool submit "$work/submission.zip" "${auth[@]}" --wait --timeout 45m --output-format json > "$result" ||
   [[ "$(plutil -extract status raw "$result")" != Accepted ]]; then
  if id=$(plutil -extract id raw "$result"); then
    echo "Notarization was not accepted. Submission ID $id" >&2
    xcrun notarytool log "$id" "${auth[@]}" || true
  fi
  exit 1
fi
echo "Apple accepted submission $(plutil -extract id raw "$result")"
xcrun stapler staple "$app"
mkdir -p "$(dirname "$output")"
ditto -c -k --sequesterRsrc --keepParent "$app" "$output"
# Verify the distribution a customer will actually extract.
ditto -x -k "$output" "$work/final"
final="$work/final/Whatever Editor.app"
codesign --verify --deep --strict --verbose=2 "$final"
xcrun stapler validate "$final"
spctl --assess --type execute --verbose=2 "$final"
