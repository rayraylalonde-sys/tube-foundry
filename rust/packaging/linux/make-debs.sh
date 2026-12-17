#!/usr/bin/env bash
# Builds the two Debian / Ubuntu packages from a release build (run from rust/, after `cargo build --release`):
#   dist/tube-foundry_<version>_amd64.deb          the standalone app with the recorder, menu entry and icons
#   dist/tube-foundry-plugin_<version>_amd64.deb   the VST3 and CLAP plugin (no recorder), in /usr/lib/vst3 and /usr/lib/clap
# Double-clicking either one opens it in the software installer (Discover on Kubuntu).
set -euo pipefail
cd "$(dirname "$0")/../.."
version="${1:-$(sed -n 's/^version *= *"\(.*\)"/\1/p' Cargo.toml | head -1)}"
arch=amd64
id=com.artificialroots.TubeFoundry
out=dist
mkdir -p "$out"
maint="Ray-Ray Lalonde <271874530+rayraylalonde-sys@users.noreply.github.com>"
home="https://github.com/rayraylalonde-sys/tube-foundry"
libs="libasound2t64 | libasound2, libjack-jackd2-0 | libjack0 | pipewire-jack, libx11-6, libx11-xcb1, libxcursor1, libxcb1, libgl1, libvulkan1, libc6 (>= 2.31)"
doc() {  # copyright and license notices every package carries
    install -Dm644 ../LICENSE "$1/usr/share/doc/$2/LICENSE"
    install -Dm644 ../README.md "$1/usr/share/doc/$2/README.md"
    cat > "$1/usr/share/doc/$2/copyright" <<C
Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/
Upstream-Name: Tube Foundry
Source: $home
Comment: Tube Foundry is a fork of Jwala by gvrocksnow (https://github.com/gvrocksnow/jwala-amp-sim),
 created by Ray-Ray Lalonde (https://www.artificialroots.com/). It is not affiliated with or distributed
 by the Jwala project. Thanks to gvrocksnow and the Jwala contributors.

Files: *
Copyright: gvrocksnow and the Jwala contributors
           2026 Ray-Ray Lalonde
License: GPL-3+
 On Debian systems the full text is in /usr/share/common-licenses/GPL-3.

Files: assets/*
Copyright: gvrocksnow and the Jwala contributors
           2026 Ray-Ray Lalonde
License: CC-BY-SA-4.0
C
}
control() {  # $1 root, $2 package, $3 depends, $4 summary, $5 description, $6 extra fields (optional)
    mkdir -p "$1/DEBIAN"
    cat > "$1/DEBIAN/control" <<C
Package: $2
Version: $version
Architecture: $arch
Maintainer: $maint
Section: sound
Priority: optional
Homepage: $home
Depends: $3
Installed-Size: $(du -ks "$1" | cut -f1)
${6:+$6
}Description: $4
$(printf '%s\n' "$5" | fold -s -w 78 | sed 's/^/ /')
C
}
credit="Tube Foundry is a fork of Jwala by gvrocksnow, created by Ray-Ray Lalonde (artificialroots.com). It is not affiliated with the Jwala project."

# --- the standalone
r=$(mktemp -d); trap 'rm -rf "$r" "${p:-}"' EXIT
install -Dm755 target/release/tube-foundry "$r/usr/lib/tube-foundry/tube-foundry"
install -Dm755 packaging/linux/tube-foundry.sh "$r/usr/bin/tube-foundry"
mkdir -p "$r/usr/share/applications"
# full path, so a copy in ~/.local/bin (an older install) is not started instead
sed "s|^Exec=tube-foundry|Exec=/usr/bin/tube-foundry|" packaging/linux/$id.desktop > "$r/usr/share/applications/$id.desktop"
chmod 644 "$r/usr/share/applications/$id.desktop"
install -Dm644 packaging/linux/$id.metainfo.xml "$r/usr/share/metainfo/$id.metainfo.xml"
for n in 16 24 32 48 64 128 256 512; do
    install -Dm644 "../assets/appicon/foundry_$n.png" "$r/usr/share/icons/hicolor/${n}x${n}/apps/$id.png"
done
doc "$r" tube-foundry
control "$r" tube-foundry "$libs" "guitar amp simulator with effects and an eight-track recorder" \
"Pedals, three amps, speaker cabinets with movable mics, a graphic EQ, stereo effects, a tuner and an eight-track recorder where every take keeps its amp and effects. Runs on JACK or ALSA, including PipeWire's JACK.
.
$credit" "Recommends: pipewire-jack"
chmod -R go-w "$r"
dpkg-deb --root-owner-group --build "$r" "$out/tube-foundry_${version}_$arch.deb"

# --- the plugin
p=$(mktemp -d)
install -Dm755 target/release/libjwala_plugin.so "$p/usr/lib/vst3/Tube Foundry.vst3/Contents/x86_64-linux/Tube Foundry.so"
mkdir -p "$p/usr/lib/clap"
ln -s "../vst3/Tube Foundry.vst3/Contents/x86_64-linux/Tube Foundry.so" "$p/usr/lib/clap/Tube Foundry.clap"
doc "$p" tube-foundry-plugin
control "$p" tube-foundry-plugin "$(echo "$libs" | sed 's/libjack-jackd2-0 | libjack0 | pipewire-jack, //')" "guitar amp simulator plugin (VST3 and CLAP)" \
"Tube Foundry's amps, pedals, cabinets, EQ and effects as a VST3 and CLAP plugin for your DAW. The recorder is only in the standalone app (package tube-foundry).
.
$credit"
chmod -R go-w "$p"
dpkg-deb --root-owner-group --build "$p" "$out/tube-foundry-plugin_${version}_$arch.deb"
ls -l "$out"/*.deb
