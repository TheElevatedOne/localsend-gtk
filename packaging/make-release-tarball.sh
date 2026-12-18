#!/bin/sh
# Build a release tarball: dist/localsend-gtk-<version>-linux-<arch>.tar.gz, laid out for /usr.
# Usage: packaging/make-release-tarball.sh <version> [arch]
# Needs target/release/localsend (cargo build --release --package localsend-gtk).
set -eu
version=$1
arch=${2:-$(uname -m)}
root=$(cd "$(dirname "$0")/.." && pwd)
name="localsend-gtk-$version-linux-$arch"
stage=$(mktemp -d)
trap 'rm -rf "$stage"' EXIT

"$root/packaging/install.sh" "$root/target/release/localsend" "$stage/$name"
strip "$stage/$name/bin/localsend"
cp "$root/README.md" "$root/CHANGELOG.md" "$root/LICENSE" "$stage/$name/"
mkdir -p "$root/dist"
tar --owner=0 --group=0 -C "$stage" -czf "$root/dist/$name.tar.gz" "$name"
(cd "$root/dist" && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "$root/dist/$name.tar.gz"
