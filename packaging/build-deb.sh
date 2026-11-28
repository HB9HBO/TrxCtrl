#!/bin/sh
# Build a Debian package (amd64) from the release binary.
# Usage: packaging/build-deb.sh   → target/debian/trxctrl_<version>_amd64.deb
set -eu
umask 022
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
ARCH=$(dpkg --print-architecture)
cargo build --release --locked

STAGE=target/debian/stage
rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$STAGE/usr/share/applications" \
         "$STAGE/usr/share/icons/hicolor/scalable/apps" "$STAGE/usr/share/doc/trxctrl"

install -m 0755 -s target/release/trxctrl "$STAGE/usr/bin/trxctrl"
install -m 0644 packaging/trxctrl.desktop "$STAGE/usr/share/applications/trxctrl.desktop"
install -m 0644 packaging/trxctrl.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/trxctrl.svg"
install -m 0644 README.md "$STAGE/usr/share/doc/trxctrl/README.md"

cat > "$STAGE/usr/share/doc/trxctrl/copyright" <<EOT
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: TrxCtrl
Source: https://github.com/HB9HBO/TrxCtrl

Files: *
Copyright: 2026 HB9HBO
License: GPL-3.0-or-later
 On Debian systems, the full text of the GNU General Public License
 version 3 can be found in /usr/share/common-licenses/GPL-3.
EOT

printf 'trxctrl (%s-1) unstable; urgency=medium\n\n  * Release %s, see https://github.com/HB9HBO/TrxCtrl/releases\n\n -- HB9HBO <hb9hbo@users.noreply.github.com>  %s\n' \
    "$VERSION" "$VERSION" "$(date -R)" | gzip -9n > "$STAGE/usr/share/doc/trxctrl/changelog.Debian.gz"

# Library dependencies of the binary (dpkg-shlibdeps expects debian/control).
WORK=target/debian/work
rm -rf "$WORK"
mkdir -p "$WORK/debian"
cp packaging/debian/control "$WORK/debian/control"
SHLIBS=$(cd "$WORK" && dpkg-shlibdeps -O "../../../$STAGE/usr/bin/trxctrl" | sed -n 's/^shlibs:Depends=//p')

SIZE=$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
sed -n '/^Package:/,$p' packaging/debian/control \
  | sed -e "s/^Architecture: .*/Architecture: $ARCH/" -e "s/\${shlibs:Depends}/$SHLIBS/" \
  | awk -v v="$VERSION-1" -v s="$SIZE" '
      /^Package:/ { print; print "Version: " v; next }
      /^Architecture:/ { print; print "Maintainer: HB9HBO <hb9hbo@users.noreply.github.com>";
                         print "Section: hamradio"; print "Priority: optional";
                         print "Installed-Size: " s; print "Homepage: https://github.com/HB9HBO/TrxCtrl"; next }
      { print }' > "$STAGE/DEBIAN/control"

OUT="target/debian/trxctrl_${VERSION}-1_${ARCH}.deb"
fakeroot dpkg-deb --build -Zxz "$STAGE" "$OUT" >/dev/null
echo "$OUT"
