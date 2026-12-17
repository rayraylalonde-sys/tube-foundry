#!/usr/bin/env bash
# Builds Tube Foundry on Linux and packages it into dist/:
#   tube-foundry_<version>_amd64.deb, tube-foundry-plugin_<version>_amd64.deb   (packaging/linux/make-debs.sh)
# Needs Rust and the libraries listed in the README.
set -euo pipefail
cd "$(dirname "$0")"
command -v cargo >/dev/null || export PATH="$HOME/.cargo/bin:$PATH"
cargo build --release --locked
rm -rf dist
bash packaging/linux/make-debs.sh "$@"
