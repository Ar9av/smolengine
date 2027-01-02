#!/bin/sh
# Checks the limits in README.md on release builds, and that Mac and web end a play in the same world.
# Needs a Mac, Node, and: rustup target add wasm32-unknown-unknown x86_64-unknown-linux-musl
set -eu
cd "$(dirname "$0")/.."
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Rust's own strip step fails on some Mac toolchains, so the Mac program is stripped here.
cargo build -q --release --config profile.release.strip=false & mac=$!
cargo build -q --release --target x86_64-unknown-linux-musl --target-dir target/linux & linux=$!
sh web/build.sh & web=$!
wait $mac; wait $linux; wait $web

cp target/release/smolengine "$work/smolengine"
/usr/bin/strip "$work/smolengine" 2>/dev/null
codesign -s - -f "$work/smolengine" 2>/dev/null
player=target/web/player

failed=0
limit() { # name, value, limit
  if [ "$2" -le "$3" ]; then echo "ok      $1: $2 (limit $3)"; else echo "FAILED  $1: $2 (limit $3)"; failed=1; fi
}
limit "Mac program, bytes" "$(stat -f %z "$work/smolengine")" 6500000
limit "Linux program, bytes" "$(stat -f %z target/linux/x86_64-unknown-linux-musl/release/smolengine)" 6500000
limit "web build gzipped, bytes" "$(cat $player/* | wc -c)" 2000000

/usr/bin/time -l "$work/smolengine" play tests/busy long > "$work/busy" 2> "$work/time"
limit "memory with 500 things, bytes" "$(awk '/maximum resident/ {print $1}' "$work/time")" 64000000
limit "one tick of 500 things, microseconds" "$(awk '/ user / {print int($3 * 1000000 / 600)}' "$work/time")" 4000

"$work/smolengine" play games/starter win > "$work/starter"
"$work/smolengine" play tests/math all > "$work/math"
"$work/smolengine" play tests/stones fall > "$work/stones"
"$work/smolengine" play tests/wild all > "$work/wild"
"$work/smolengine" play tests/cloth all > "$work/cloth"
"$work/smolengine" play games/moth-watch win > "$work/moth"
"$work/smolengine" play tests/forest all > "$work/forest"
"$work/smolengine" play tests/wide corner > "$work/wide"
"$work/smolengine" play tests/powers all > "$work/powers"
"$work/smolengine" play tests/roads all > "$work/roads"
"$work/smolengine" play tests/drawn up > "$work/drawn"
"$work/smolengine" play tests/broken all > "$work/broken"
"$work/smolengine" play tests/valley there-and-back > "$work/valley"
"$work/smolengine" play tests/scene all > "$work/scene"
"$work/smolengine" play tests/fighters all > "$work/fighters"
"$work/smolengine" play tests/patrol all > "$work/patrol"
mine=$(sed -n 's/.*world hash //p' "$work/busy" "$work/starter" "$work/math" "$work/stones" "$work/wild" "$work/cloth" "$work/moth" "$work/forest" "$work/wide" "$work/powers" "$work/roads" "$work/drawn" "$work/broken" "$work/valley" "$work/scene" "$work/fighters" "$work/patrol" | tr '\n' ' ')
cp web/player.js "$work/player.mjs" && node --check "$work/player.mjs" || { echo "FAILED  web/player.js has a mistake"; exit 1; }
node tests/pad.mjs || { echo "FAILED  a gamepad in the browser"; failed=1; }
theirs=$(node tests/web.mjs tests/busy long games/starter win tests/math all tests/stones fall tests/wild all tests/cloth all games/moth-watch win tests/forest all tests/wide corner tests/powers all tests/roads all tests/drawn up tests/broken all tests/valley there-and-back tests/scene all tests/fighters all tests/patrol all)
if [ "$mine" = "$theirs" ]; then echo "ok      Mac and web end seventeen plays in the same worlds: $mine"; else echo "FAILED  Mac ends in $mine, web in $theirs"; failed=1; fi
exit $failed
