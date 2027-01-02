#!/bin/sh
# Writes https://smolengine.com into target/site: the page, and the player that opens links. It needs `web/build.sh` before, and
# the program: sh site/build.sh target/release/smolengine. Then `npx wrangler deploy` in this folder puts it online.
set -eu
smol=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
cd "$(dirname "$0")/.."
rm -rf target/site && mkdir -p target/site/play
cp site/*.jpg target/site/
cp target/web/player/* target/site/play/
mb=$(cat target/web/player/* | wc -c | awk '{ printf "%.1f", $1 / 1e6 }')
for game in pier valley-run moth-watch last-light biplane marble topple; do
  link=$("$smol" share "games/$game" --at https://smolengine.com/play/ | grep '^https')
  echo "$game ${link#https://smolengine.com}"
done | awk -v mb="$mb" '
  NR == FNR { link[$1] = $2; long[$1] = length($2) - 7; next }
  { for (g in link) {
      gsub("{{" g "}}", link[g]); gsub("{{" g ".long}}", long[g])
      gsub("{{" g ".text}}", "smolengine.com/play/<b>" substr(link[g], 7) "</b>")
    }
    gsub("{{player}}", mb); print }' - site/index.html > target/site/index.html
if grep -n '{{' target/site/index.html; then echo "something is not filled in"; exit 1; fi
