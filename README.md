# libreflight

RP2350 flight controller firmware built on Embassy, with a desktop configurator
for [libreFC](https://github.com/leshow/libreFC) and
[libreESC](https://github.com/leshow/libreESC). The PID gains are still untuned.

**Arming commands all four motors to spin immediately.** Remove propellers
for bench checks. Use the arm switch to stop the motors. See
[arming and low throttle](firmware/README.md#arming).

## Getting started

Use stable Rust with Cargo. Initialize the DShot submodule before running
Cargo, even for desktop builds.

```sh
git submodule update --init
cargo test
cargo run -p configurator
```

For the RP2350, install the target and build both boards. Run firmware Cargo
commands inside `firmware/` so Cargo picks up the Cortex-M33 settings and
flash aliases from [its config](firmware/.cargo/config.toml).

```sh
rustup target add thumbv8m.main-none-eabihf
(cd firmware && cargo build --profile firmware)
```

See the [firmware guide](firmware/README.md) for wiring, motor setup,
board selection and flashing. The [PID tuning tab](firmware/README.md#pid-tuning)
lets you edit controller gains and leveling and compare simulated responses.
Use [Rates](firmware/README.md#rates) to limit pilot throttle in both modes
and adjust Acro roll and pitch. Save each tab separately, then disconnect
to reboot and apply changes.

## Commands

[just](https://github.com/casey/just) is optional. Run `just` to list the
shortcuts. These examples start at the repository root.

| Task                             | Shortcut                   | Without just                                                                                          |
| -------------------------------- | -------------------------- | ----------------------------------------------------------------------------------------------------- |
| Open the configurator            | `just config`              | `cargo run -p configurator`                                                                           |
| Run host tests with all features | `just test`                | `cargo test --all-features`                                                                           |
| Format the workspace             | `just fmt`                 | `cargo fmt --all`                                                                                     |
| Build both boards                | `just build`               | `(cd firmware && cargo build --profile firmware)`                                                     |
| Show flash and RAM use           | `just size mini_zero`      | `(cd firmware && cargo rustc --profile firmware --bin mini_zero -- -C link-arg=--print-memory-usage)` |
| Flash and stream logs over SWD   | `just flash mini_zero`     | `(cd firmware && cargo flash-probe --bin mini_zero)`                                                  |
| Flash over USB in BOOTSEL mode   | `just flash-usb mini_zero` | `(cd firmware && cargo flash-usb --bin mini_zero)`                                                    |
| Reattach to logs over SWD        | `just attach mini_zero`    | `probe-rs attach --chip RP235x --protocol swd target/thumbv8m.main-none-eabihf/firmware/mini_zero`    |
| Reset over SWD                   | `just reset`               | `probe-rs reset --chip RP235x --protocol swd`                                                         |

Use `libre_fc` or `mini_zero` to match your board. `just size` defaults to
`libre_fc` and reports link-time memory use, excluding runtime stack usage.

Each of these shortcuts runs its Cargo command twice, once from the root
for the host and once from `firmware/` for the RP2350.

| Shortcut      | Cargo command                                              |
| ------------- | ---------------------------------------------------------- |
| `just check`  | `cargo check --all-targets --all-features`                 |
| `just clippy` | `cargo clippy --all-targets --all-features -- -D warnings` |
| `just doc`    | `cargo doc --no-deps --all-features`                       |

## Workspace

The four crates share [Cargo.toml](Cargo.toml), one lockfile and a root
`target/` directory.

- [flight-core](flight-core/) contains hardware-independent flight logic,
  including sensor fusion, PID control, mixing, motor test limits and the
  flash record format.
- [protocol](protocol/) defines USB messages shared by both ends.
- [configurator](configurator/) is the desktop application.
- [firmware](firmware/) runs Embassy, configures the hardware and handles
  flash I/O for the two boards.

The first three are the default members. From the root, `cargo test` runs
their tests on the host. Use `cargo test -p flight-core` for just the flight
logic. The firmware requires a separate cross-build, so avoid
`cargo test --workspace` on the host.

The `firmware` profile inherits release settings and enables size optimization,
LTO and debug symbols for probe logging. The desktop release profile keeps
Cargo's defaults.

## TODO

- [ ] Add accelerometer calibration to Setup and persist offsets alongside the motor layout.
- [ ] Add Blackbox logging for gyro samples, rate setpoints, PID terms, motor commands and loop timing.

Split out of [embassy_drone](https://github.com/leshow/embassy_drone) with history.
