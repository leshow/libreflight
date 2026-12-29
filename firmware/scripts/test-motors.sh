#!/bin/sh
set -eu

# run the board's motor and flash tests on the host
cd "$(dirname "$0")/../../protocol"
target_dir=${CARGO_TARGET_DIR:-target}
cargo build --locked
for module in setup flash; do
    rustc --edition 2024 --test "../firmware/src/$module.rs" \
        -L "dependency=$target_dir/debug/deps" \
        --extern "protocol=$target_dir/debug/libprotocol.rlib" \
        -o "$target_dir/debug/$module-tests"
    "$target_dir/debug/$module-tests"
done
