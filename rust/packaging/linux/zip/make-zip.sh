#!/usr/bin/env bash
# Makes Tube-Foundry-<version>.zip: the standalone app with install.sh, which installs it for the current user into
# ~/.local (over an older version; settings, presets and recordings stay).
#   bash packaging/linux/zip/make-zip.sh 1.4      (from rust/, after cargo build --release)
set -euo pipefail
cd "$(dirname "$0")/../../.."
v="${1:?version, e.g. 1.4}"; d="dist/Tube-Foundry-$v"
rm -rf "$d" && mkdir -p "$d/icons"
cp target/release/tube-foundry "$d/" && strip "$d/tube-foundry"
for n in 16 24 32 48 64 128 256 512; do cp "../assets/appicon/foundry_$n.png" "$d/icons/tube-foundry_$n.png"; done
cp ../LICENSE packaging/linux/zip/README.txt "$d/"
install -m755 packaging/linux/zip/install.sh "$d/"
(cd dist && rm -f "Tube-Foundry-$v.zip" && zip -q -9 -r "Tube-Foundry-$v.zip" "Tube-Foundry-$v")
echo "dist/Tube-Foundry-$v.zip"
