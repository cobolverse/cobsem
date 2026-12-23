#!/bin/sh
# Each pair in tests/equivalent, run with GnuCOBOL: both sides must print the
# same, or a rule cobsem relies on is wrong. (cargo test checks that cobsem
# calls each pair the same.)
set -eu
cd "$(dirname "$0")/.."
export COB_CFLAGS="${COB_CFLAGS:--O0 -pipe}"
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
n=0
bad=0
for old in tests/equivalent/*.old.cbl; do
  name=$(basename "$old" .old.cbl)
  for side in old new; do
    cobc -x -w -o "$tmp/$name.$side" "tests/equivalent/$name.$side.cbl"
    "$tmp/$name.$side" > "$tmp/$name.$side.out" 2>&1
  done
  if ! cmp -s "$tmp/$name.old.out" "$tmp/$name.new.out" || ! [ -s "$tmp/$name.old.out" ]; then
    echo "$name: the two sides print different things, or nothing"
    diff "$tmp/$name.old.out" "$tmp/$name.new.out" || true
    bad=1
  fi
  n=$((n + 1))
done
echo "equivalents: $n pairs run"
exit $bad
