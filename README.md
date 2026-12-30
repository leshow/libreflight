# libreflight

Rust flight controller firmware for the RP2350, built on embassy. WIP, the PID gains are untuned.

Aims to run on the [libreFC](https://github.com/leshow/libreFC) board & [libreESC](https://github.com/leshow/libreESC)

- `firmware/` - RP2350 firmware, see its [README](firmware/README.md)
- `firmware-libs/` - hardware independent flight code (fusion, PID, mixer), testable on the host
- `protocol/` - messages between the firmware and the configurator
- `configurator/` - desktop app for setting up a board, `cargo run` in there starts it

```sh
git submodule update --init # our embassy-dshot fork
cd firmware && cargo build --release
```

Common commands are in the `justfile`. Install [just](https://github.com/casey/just), then:

```sh
just      # list the commands
just test # run all the host tests
```

Split out of [embassy_drone](https://github.com/leshow/embassy_drone) with history.
