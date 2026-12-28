#!/usr/bin/env bash
# Builds every adapter in its own dependency graph. Logs: results/build/<name>.log
cd "$(dirname "$0")" && mkdir -p results/build
export CARGO_TARGET_DIR="$PWD/target"
# With the Visual Studio generator the cmake crate drops /O2, leaving zlib-ng unoptimised. Ninja keeps it.
case "$OSTYPE" in msys*|cygwin*) export CMAKE_GENERATOR=Ninja ;; esac
for a in ${@:-$(ls adapters)}; do
  if (cd adapters/$a && cargo build --release) > results/build/$a.log 2>&1; then echo "ok   $a"; else echo "FAIL $a"; fi
done
