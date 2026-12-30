# list the commands
default:
    @just --list

# launch the desktop configurator
config:
    cargo run -p configurator

# build both boards, or pass --bin and a board name
build *args:
    cd firmware && cargo build --profile firmware {{ args }}

# run the host tests, including motor safety and flash records
test:
    cargo test --all-features

# check all host and firmware targets
check:
    cargo check --all-targets --all-features
    cd firmware && cargo check --all-targets --all-features

# format every workspace member
fmt:
    cargo fmt --all

# lint both targets
clippy:
    cargo clippy --all-targets --all-features -- -D warnings
    cd firmware && cargo clippy --all-targets --all-features -- -D warnings

# build host and firmware docs
doc:
    cargo doc --no-deps --all-features
    cd firmware && cargo doc --no-deps --all-features

# print linker memory usage for one board
size board="libre_fc" *args:
    cd firmware && cargo rustc --profile firmware --bin {{ board }} {{ args }} -- -C link-arg=--print-memory-usage

# flash over the debug probe and stream logs
flash board *args:
    cd firmware && cargo flash-probe --bin {{ board }} {{ args }}

# flash over usb in bootsel mode
flash-usb board *args:
    cd firmware && cargo flash-usb --bin {{ board }} {{ args }}

# reattach logging to a running board
attach board:
    probe-rs attach --chip RP235x --protocol swd target/thumbv8m.main-none-eabihf/firmware/{{ board }}

# reset the board over the debug probe
reset:
    probe-rs reset --chip RP235x --protocol swd
