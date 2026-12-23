#!/bin/sh
# src/layout.rs is a copy of cobls's, which cobls's own CI checks against
# GnuCOBOL. This fails if the copy was edited here. Usage: layout-same.sh COBLS_DIR
set -eu
cobls=$(cd "$1" && pwd)
cd "$(dirname "$0")/.."
rev=$(sed -n 's/.*src\/layout.rs at \([0-9a-f]*\).*/\1/p' src/layout.rs)
tail -n +4 src/layout.rs | { git -C "$cobls" show "$rev:src/layout.rs" | diff - /dev/fd/3; } 3<&0
echo "layout: src/layout.rs is cobls's at $rev"
