#!/bin/sh
# Build from the checkout without installing or changing system services.
set -eu
cd "$(dirname "$0")/.."
test "$(dpkg --print-architecture)" = amd64 || { echo 'This package targets amd64.' >&2; exit 1; }
cargo build --release --offline --locked -j1
version=$(awk -F'"' '/^version = /{print $2;exit}' Cargo.toml)
out=target/dist
mkdir -p "$out"
stage=$(mktemp -d target/pkg.XXXXXXXX)
trap 'rm -rf -- "$stage"' EXIT
root="$stage/package"
app="$root/usr/lib/kyomei-verse"
install -Dm755 target/release/auxora "$app/auxora"
install -Dm644 assets/BBHHegarty-Regular.ttf "$app/assets/BBHHegarty-Regular.ttf"
install -Dm644 assets/BBHHegarty-OFL.txt "$app/assets/BBHHegarty-OFL.txt"
install -Dm644 README.md "$app/README.md"
tar -C "$root/usr/lib" -czf "$out/kyomei-verse-${version}-linux-amd64.tar.gz" kyomei-verse
mkdir -p "$root/DEBIAN" "$root/usr/bin" "$root/usr/share/applications"
ln -s ../lib/kyomei-verse/auxora "$root/usr/bin/kyomei-verse"
cat > "$root/DEBIAN/control" <<EOF
Package: kyomei-verse
Version: $version
Architecture: amd64
Section: sound
Priority: optional
Maintainer: Kyomei Verse contributors <noreply@users.noreply.github.com>
Depends: libc6 (>= 2.39), libgcc-s1, libgtk-4-1, libglib2.0-0t64 | libglib2.0-0, libjson-c5, libfontconfig1, libcairo2, libpango-1.0-0, libpangocairo-1.0-0, libgdk-pixbuf-2.0-0, curl, ca-certificates
Recommends: fonts-noto-core
Description: Kyomei Verse kinetic lyrics display
 Native GTK desktop lyrics with MPRIS playback controls and local LRC support.
EOF
cat > "$root/usr/share/applications/kyomei-verse.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=Kyomei Verse
Comment=Display synchronized lyrics for desktop music players
Exec=kyomei-verse
Icon=audio-x-generic
Terminal=false
Categories=AudioVideo;Audio;Music;
EOF
dpkg-deb --root-owner-group --build "$root" "$out/kyomei-verse_${version}_amd64.deb"
(cd "$out" && sha256sum "kyomei-verse_${version}_amd64.deb" "kyomei-verse-${version}-linux-amd64.tar.gz" > SHA256SUMS)
