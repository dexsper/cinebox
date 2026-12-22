#!/usr/bin/env bash
# Recreate crates/vendor/egui_glow: the crates.io release plus egui_glow.patch next to it,
# which makes it run on OpenGL ES 2 (https://github.com/emilk/egui/issues/8111).
#
#   ./scripts/vendor-egui-glow.sh
#
# To update egui, bump the egui versions in Cargo.toml and run this. The version
# comes from the egui_glow line there. If the patch no longer applies, upstream
# changed the same lines: port it, or drop the vendored copy once upstream has the fix.

set -euo pipefail

repo="$(cd "$(dirname "$0")/.." && pwd)"
cd "$repo"

version="$(sed -n 's/^egui_glow = .*version = "\([^"]*\)".*/\1/p' Cargo.toml)"
if [ -z "$version" ]; then
  echo "No egui_glow version in Cargo.toml" >&2
  exit 1
fi

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

curl -fsSL --retry 3 -o "$work/egui_glow.crate" "https://static.crates.io/crates/egui_glow/egui_glow-$version.crate"
curl -fsSL --retry 3 -o "$work/LICENSE-MIT" "https://raw.githubusercontent.com/emilk/egui/$version/LICENSE-MIT"
tar -xzf "$work/egui_glow.crate" -C "$work"

crate="$work/egui_glow-$version"
mv "$work/LICENSE-MIT" "$crate/"
rm -f "$crate/Cargo.lock" "$crate/Cargo.toml.orig" "$crate/.cargo_vcs_info.json"

# Patched before it replaces the current copy, so a failed patch changes nothing.
patch="$repo/crates/vendor/egui_glow.patch"
(cd "$crate" && GIT_CEILING_DIRECTORIES="$work" git apply "$patch")

rm -rf crates/vendor/egui_glow
mv "$crate" crates/vendor/egui_glow

echo "Vendored egui_glow $version"
