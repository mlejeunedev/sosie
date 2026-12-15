#!/usr/bin/env bash
# Builds the Linux packages (model included), in target/dist: a .deb for
# Debian/Ubuntu and a .tar.gz to unpack anywhere. Run on Linux x86_64.
set -euo pipefail
cd "$(dirname "$0")/../../../.."
packaging=apps/sosie-desktop/packaging
target=x86_64-unknown-linux-gnu

version="$(sed -n 's/^version = "\(.*\)"/\1/p' apps/sosie-desktop/Cargo.toml | head -1)"
"$packaging/fetch-model.sh"
cargo build -p sosie-desktop --release --locked --target "$target"

stage=target/dist/linux
rm -rf "$stage"

# The app finds its model in `ner-model/`, next to the real executable.
files="$stage/Sosie-$version-linux-x86_64"
mkdir -p "$files/ner-model"
install -m755 "target/$target/release/sosie-desktop" "$files/"
for f in config.json model.safetensors tokenizer.json; do
  install -m644 "models/xlmr-ner-hrl/$f" "$files/ner-model/"
done
install -m644 "$packaging/MODEL_NOTICE.txt" "$files/ner-model/NOTICE.txt"
install -m644 LICENSE.md "$files/"
tar -C "$stage" -czf "target/dist/Sosie-$version-linux-x86_64.tar.gz" "$(basename "$files")"

root="$stage/deb"
mkdir -p "$root/DEBIAN" "$root/opt" "$root/usr/bin" "$root/usr/share/applications" \
  "$root/usr/share/icons/hicolor/256x256/apps"
mv "$files" "$root/opt/sosie"
ln -s /opt/sosie/sosie-desktop "$root/usr/bin/sosie-desktop"
install -m644 "$packaging/linux/sosie-desktop.desktop" "$root/usr/share/applications/"
install -m644 "$packaging/icons/sosie.png" \
  "$root/usr/share/icons/hicolor/256x256/apps/sosie-desktop.png"
cat > "$root/DEBIAN/control" <<CONTROL
Package: sosie-desktop
Version: $version
Architecture: amd64
Maintainer: Sosie <https://github.com/mlejeunedev/sosie>
Installed-Size: $(du -sk "$root" | cut -f1)
Depends: libc6, libfontconfig1, libvulkan1, libwayland-client0, libx11-xcb1, libxcb1, libxkbcommon0, libxkbcommon-x11-0
Recommends: mesa-vulkan-drivers, xdg-desktop-portal
Section: utils
Priority: optional
Homepage: https://github.com/mlejeunedev/sosie
Description: Offline document anonymizer
 Finds the personal data of a text, Word, CSV or PDF document and writes a
 copy without it. Everything runs on the computer; nothing is sent anywhere.
CONTROL
# Weights barely compress: fast gzip, readable by every dpkg.
dpkg-deb --root-owner-group -Zgzip -z1 --build "$root" "target/dist/Sosie-$version-linux-x86_64.deb"
ls -lh target/dist/Sosie-*-linux-*
