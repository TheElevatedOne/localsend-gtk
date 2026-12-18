#!/bin/sh
# Installs the app laid out for a prefix: bin/, share/applications, icons, metainfo and shell completions.
# Usage: packaging/install.sh <localsend binary> <prefix dir, e.g. "$pkgdir/usr">
set -eu
binary=$1
prefix=$2
root=$(cd "$(dirname "$0")/.." && pwd)
data="$root/gtk/data"

install -Dm755 "$binary" "$prefix/bin/localsend"
install -Dm644 "$data/org.localsend.localsend_app.desktop" -t "$prefix/share/applications"
install -Dm644 "$data/org.localsend.localsend_app.metainfo.xml" -t "$prefix/share/metainfo"
(cd "$data/icons" && find hicolor -type f -exec install -Dm644 {} "$prefix/share/icons/{}" \;)
install -Dm644 "$data/completions/localsend.bash" "$prefix/share/bash-completion/completions/localsend"
install -Dm644 "$data/completions/_localsend" -t "$prefix/share/zsh/site-functions"
install -Dm644 "$data/completions/localsend.fish" -t "$prefix/share/fish/vendor_completions.d"
