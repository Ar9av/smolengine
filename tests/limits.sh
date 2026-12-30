#!/bin/sh
# Checks the limits in README.md on release builds, and that Mac and web end a play in the same world.
# Needs a Mac, Node, and: rustup target add wasm32-unknown-unknown x86_64-unknown-linux-musl
set -eu
cd "$(dirname "$0")/.."
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=rust-lld
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# Rust's own strip step fails on some Mac toolchains, so the Mac program is stripped here.
cargo build -q --release --config profile.release.strip=false & mac=$!
cargo build -q --release --target x86_64-unknown-linux-musl --target-dir target/linux & linux=$!
cargo build -q --release --target wasm32-unknown-unknown --target-dir target/web --example web --example web_draw & web=$!
wait $mac; wait $linux; wait $web

cp target/release/smolengine "$work/smolengine"
/usr/bin/strip "$work/smolengine" 2>/dev/null
codesign -s - -f "$work/smolengine" 2>/dev/null
wasm=target/web/wasm32-unknown-unknown/release/examples/web.wasm
# The one with graphics needs a browser, so it only counts for the size.
gzip -9c ${wasm%web.wasm}web_draw.wasm > "$work/web.gz"

failed=0
limit() { # name, value, limit
  if [ "$2" -le "$3" ]; then echo "ok      $1: $2 (limit $3)"; else echo "FAILED  $1: $2 (limit $3)"; failed=1; fi
}
limit "Mac program, bytes" "$(stat -f %z "$work/smolengine")" 5000000
limit "Linux program, bytes" "$(stat -f %z target/linux/x86_64-unknown-linux-musl/release/smolengine)" 6000000
limit "web build gzipped, bytes" "$(stat -f %z "$work/web.gz")" 1500000

/usr/bin/time -l "$work/smolengine" play tests/busy long > "$work/busy" 2> "$work/time"
limit "memory with 500 things, bytes" "$(awk '/maximum resident/ {print $1}' "$work/time")" 64000000
limit "one tick of 500 things, microseconds" "$(awk '/ user / {print int($3 * 1000000 / 600)}' "$work/time")" 4000

"$work/smolengine" play games/starter win > "$work/starter"
mine=$(sed -n 's/.*world hash //p' "$work/busy" "$work/starter" | tr '\n' ' ')
theirs=$(node -e '
  const module = new WebAssembly.Module(require("fs").readFileSync(process.argv[1]));
  // Some packages ask for browser functions. Playing must not need any, so each one here only fails.
  const browser = {};
  for (const { module: from, name } of WebAssembly.Module.imports(module))
    (browser[from] ??= {})[name] = () => { throw new Error("a play called the browser: " + name) };
  const wasm = new WebAssembly.Instance(module, browser);
  for (const play of ["busy", "starter"])
    process.stdout.write(BigInt.asUintN(64, wasm.exports[play]()).toString(16).padStart(16, "0") + " ");' $wasm)
if [ "$mine" = "$theirs" ]; then echo "ok      Mac and web end both plays in the same worlds: $mine"; else echo "FAILED  Mac ends in $mine, web in $theirs"; failed=1; fi
exit $failed
