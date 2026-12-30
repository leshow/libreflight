# list the commands
default:
    @just --list

# run all the host tests
test: test-motors
    cd protocol && cargo test --all-features
    cd firmware-libs && cargo test --all-features
    cd configurator && cargo test --all-features

# test the firmware's motor and flash logic on the host
test-motors:
    #!/bin/sh
    set -eu
    # cargo test can't run in firmware/, so build these two files on their own
    cd protocol
    target_dir=${CARGO_TARGET_DIR:-target}
    cargo build --locked
    for module in setup flash; do
        rustc --edition 2024 --test "../firmware/src/$module.rs" \
            -L "dependency=$target_dir/debug/deps" \
            --extern "protocol=$target_dir/debug/libprotocol.rlib" \
            -o "$target_dir/debug/$module-tests"
        "$target_dir/debug/$module-tests"
    done

# flash over the debug probe, e.g. `just flash mini_zero`
flash board *args:
    cd firmware && cargo flash-probe --bin {{ board }} {{ args }}

# reattach logging to a running board, e.g. `just attach mini_zero`
attach board:
    probe-rs attach --chip RP235x --protocol swd firmware/target/thumbv8m.main-none-eabihf/release/{{ board }}

# reset the board over the debug probe
reset:
    probe-rs reset --chip RP235x --protocol swd
