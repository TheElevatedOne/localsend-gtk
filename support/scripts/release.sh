#!/bin/sh
# Updates the app version in all files checked by CI.
#
# Usage: support/scripts/release.sh 1.19.0
set -eu

if [ $# -ne 1 ] || ! printf '%s' "$1" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+$'; then
  echo "Usage: $0 <major.minor.patch>" >&2
  exit 1
fi
VERSION=$1
ROOT=$(cd "$(dirname "$0")/../.." && pwd)

for MANIFEST in gtk/Cargo.toml cli/Cargo.toml; do
  sed -i "0,/^version = \".*\"$/s//version = \"$VERSION\"/" "$ROOT/$MANIFEST"
  echo "$MANIFEST: version = \"$VERSION\""
done

# Cargo.lock carries the versions of the workspace crates too.
(cd "$ROOT" && cargo update --workspace --offline >/dev/null 2>&1 || cargo update --workspace >/dev/null)
echo "Cargo.lock updated"
echo "Updated to $VERSION"
