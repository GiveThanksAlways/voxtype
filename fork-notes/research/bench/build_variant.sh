#!/usr/bin/env bash
# Build vt-bench against voxtype v1.1.0 + a set of patches from patches/.
#   bench/build_variant.sh <name> [patch-file ...]
# Produces build/<name>/vt-bench. Each variant gets its own voxtype worktree
# (third_party/wt/<name>) and cargo target dir so builds don't stomp each other.
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
name=$1; shift
wt=$ROOT/third_party/wt/$name
out=$ROOT/build/$name

if [ -d "$wt" ]; then
  git -C "$wt" reset -q --hard v1.1.0 && git -C "$wt" clean -qfd
else
  git -C "$ROOT/third_party/voxtype" worktree add -q --detach "$wt" v1.1.0
fi
for p in "$@"; do
  git -C "$wt" apply "$ROOT/patches/$p"
  echo "applied $p"
done

mkdir -p "$out/src"
cp "$ROOT/bench/src/main.rs" "$out/src/"
sed "s#\.\./third_party/voxtype#$wt#" "$ROOT/bench/Cargo.toml" > "$out/Cargo.toml"
[ -f "$ROOT/bench/Cargo.lock" ] && cp "$ROOT/bench/Cargo.lock" "$out/"
# Optional extra Cargo.toml lines (e.g. [patch.crates-io] for a vendored whisper-rs-sys).
[ -n "${EXTRA_CARGO:-}" ] && printf '\n%s\n' "$EXTRA_CARGO" >> "$out/Cargo.toml"

cd "$out"
build() {
  VULKAN_SDK=$ROOT/third_party/vksdk CARGO_TARGET_DIR=$out/target \
    mise exec -C "$ROOT" -- cargo "$@" --manifest-path "$out/Cargo.toml" ${BENCH_FEATURES:+--features $BENCH_FEATURES}
}
# whisper-rs-sys's parallel shader codegen occasionally races and leaves
# undefined *_len symbols; a clean rebuild of just that crate fixes it.
build build --release -q || { build clean -q --release -p whisper-rs-sys && build build --release -q; }
cp "$out/target/release/vt-bench" "$out/vt-bench"
echo "built $out/vt-bench"
