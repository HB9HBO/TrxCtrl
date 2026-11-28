#!/bin/sh
# Build a Debian package for this machine's architecture from the release binary.
# Usage: packaging/build-deb.sh              → target/debian/trxctrl_<version>-1_<arch>.deb
#        packaging/build-deb.sh --headless   → target/debian/trxctrl-headless_<version>-1_<arch>.deb
#                                              (no GUI, no graphics libraries)
set -eu
umask 022
cd "$(dirname "$0")/.."

PKG=trxctrl
TARGET=target/release
case "${1:-}" in
    "") ;;
    --headless) PKG=trxctrl-headless; TARGET=target/headless/release ;;
    *) echo "usage: $0 [--headless]" >&2; exit 2 ;;
esac

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -n1)
ARCH=$(dpkg --print-architecture)
if [ "$PKG" = trxctrl ]; then
    cargo build --release --locked
else
    # Own target directory: the GUI build is not overwritten.
    cargo build --release --locked --no-default-features --target-dir target/headless
fi

STAGE=target/debian/stage-$PKG
DOC="$STAGE/usr/share/doc/$PKG"
rm -rf "$STAGE"
mkdir -p "$STAGE/DEBIAN" "$STAGE/usr/bin" "$DOC"

install -m 0755 -s "$TARGET/trxctrl" "$STAGE/usr/bin/trxctrl"
if [ "$PKG" = trxctrl ]; then
    # Menu entry only where there is a desktop.
    mkdir -p "$STAGE/usr/share/applications" "$STAGE/usr/share/icons/hicolor/scalable/apps"
    install -m 0644 packaging/trxctrl.desktop "$STAGE/usr/share/applications/trxctrl.desktop"
    install -m 0644 packaging/trxctrl.svg "$STAGE/usr/share/icons/hicolor/scalable/apps/trxctrl.svg"
fi
# systemd user service for the web interface (not enabled by default).
mkdir -p "$STAGE/usr/lib/systemd/user"
install -m 0644 packaging/trxctrl.service "$STAGE/usr/lib/systemd/user/trxctrl.service"
install -m 0644 README.md "$DOC/README.md"
install -m 0644 docs/INSTALL.md "$DOC/INSTALL.md"

cat > "$DOC/copyright" <<EOT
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
    "$VERSION" "$VERSION" "$(date -R)" | gzip -9n > "$DOC/changelog.Debian.gz"

# Library dependencies of the binary (dpkg-shlibdeps expects debian/control).
WORK=target/debian/work
rm -rf "$WORK"
mkdir -p "$WORK/debian"
cp packaging/debian/control "$WORK/debian/control"
SHLIBS=$(cd "$WORK" && dpkg-shlibdeps -O "../../../$STAGE/usr/bin/trxctrl" | sed -n 's/^shlibs:Depends=//p')

SIZE=$(du -sk --exclude=DEBIAN "$STAGE" | cut -f1)
# The stanza of this package: from its "Package:" line to the next empty line.
awk -v p="$PKG" '/^Package:/ { on = ($2 == p) } on && /^$/ { exit } on' packaging/debian/control \
  | sed -e "s/^Architecture: .*/Architecture: $ARCH/" -e "s/\${shlibs:Depends}/$SHLIBS/" \
  | awk -v v="$VERSION-1" -v s="$SIZE" '
      /^Package:/ { print; print "Version: " v; next }
      /^Architecture:/ { print; print "Maintainer: HB9HBO <hb9hbo@users.noreply.github.com>";
                         print "Section: hamradio"; print "Priority: optional";
                         print "Installed-Size: " s; print "Homepage: https://github.com/HB9HBO/TrxCtrl"; next }
      { print }' > "$STAGE/DEBIAN/control"

OUT="target/debian/${PKG}_${VERSION}-1_${ARCH}.deb"
fakeroot dpkg-deb --build -Zxz "$STAGE" "$OUT" >/dev/null
echo "$OUT"
