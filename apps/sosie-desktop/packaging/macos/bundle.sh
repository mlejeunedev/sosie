#!/usr/bin/env bash
# Builds Sosie.app (model included) and its .dmg, in target/dist.
# Usage: bundle.sh aarch64-apple-darwin|x86_64-apple-darwin
#
# Signing (both optional, see packaging/README.md):
#   SIGN_IDENTITY   "Developer ID Application: …"; ad-hoc signature without it
#   NOTARY_PROFILE  keychain profile made by `xcrun notarytool store-credentials`
set -euo pipefail
cd "$(dirname "$0")/../../../.."
packaging=apps/sosie-desktop/packaging
target="${1:?usage: bundle.sh <target>}"
case "$target" in
  aarch64-apple-darwin) label=macos-apple-silicon ;;
  x86_64-apple-darwin) label=macos-intel ;;
  *) echo "unknown target: $target" >&2; exit 1 ;;
esac
export MACOSX_DEPLOYMENT_TARGET=11.0

version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/sosie-desktop/Cargo.toml | head -1)"
"$packaging/fetch-model.sh"
cargo build -p sosie-desktop --release --locked --target "$target"

stage="target/dist/$label"
app="$stage/Sosie.app"
rm -rf "$stage"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources/ner-model"
cp "target/$target/release/sosie-desktop" "$app/Contents/MacOS/"
sed -e "s/@VERSION@/$version/" -e "s/@MIN_MACOS@/$MACOSX_DEPLOYMENT_TARGET/" \
  "$packaging/macos/Info.plist" > "$app/Contents/Info.plist"
plutil -lint "$app/Contents/Info.plist"
cp "$packaging/icons/sosie.icns" LICENSE.md "$app/Contents/Resources/"
# -c: instant copy-on-write clone on APFS
for f in config.json model.safetensors tokenizer.json; do
  cp -c "models/xlmr-ner-hrl/$f" "$app/Contents/Resources/ner-model/" 2>/dev/null ||
    cp "models/xlmr-ner-hrl/$f" "$app/Contents/Resources/ner-model/"
done
cp "$packaging/MODEL_NOTICE.txt" "$app/Contents/Resources/ner-model/NOTICE.txt"
xattr -cr "$app"

if [[ -n "${SIGN_IDENTITY:-}" ]]; then
  codesign --force --options runtime --timestamp --sign "$SIGN_IDENTITY" "$app"
else
  echo "SIGN_IDENTITY not set: ad-hoc signature, Gatekeeper will warn on other Macs"
  codesign --force --sign - "$app"
fi
codesign --verify --strict "$app"

ln -s /Applications "$stage/Applications"
dmg="target/dist/Sosie-$version-$label.dmg"
rm -f "$dmg"
hdiutil create -quiet -volname Sosie -srcfolder "$stage" -fs HFS+ -format UDZO "$dmg"
if [[ -n "${SIGN_IDENTITY:-}" ]]; then
  codesign --timestamp --sign "$SIGN_IDENTITY" "$dmg"
  if [[ -n "${NOTARY_PROFILE:-}" ]]; then
    xcrun notarytool submit "$dmg" --keychain-profile "$NOTARY_PROFILE" --wait
    xcrun stapler staple "$dmg"
  fi
fi
ls -lh "$dmg"
