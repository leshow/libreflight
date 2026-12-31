# rp2350 quad

Brushless follow-up to the main [esp32-s3 quad](https://github.com/leshow/embassy_drone). Brushed motors, RP2350 instead of ESP32-S3, plain `rustup`/stable instead of the Xtensa toolchain, icm42688 IMU and happymodel EP2 radio instead of wifi. More like a traditional quadcopter firmware.

Currently, everything is basically functioning but it's not been properly PID tuned. It runs fully off battery, all 4 motors spin via dshot, EP2 binds to transmitter and decodes control packets (radiomaster pocket) -- on core 2, IMU fusion and motor mixing on core 1. The sensor ODR is set to 1khz and logs confirm we are able to easily hit that target.

**This firmware should be fine to run on any rp2350 based micro controller provided you use the right gpio pins, which can be set in a new `.rs` file in `firmware/src/bin/`. Provided you set the pins to the mapping you are using for your board and are using a icm42688 imu, any rp2350a board should work. Those are really the only two hard requirements for the firmware. Everything else is your choice.**

Absolutely no warranty is extended though, run at your own risk.

## Parts list (for 1s supermini)

Included if you want to do a mini 1s drone with breakout boards. You certainly dont have to, you can use a regular flight/esc stack as well on a larger quad.

![drone frame](images/front.png)
![drone frame](images/side.png)

| Part                        | Qty | Notes                                                                                   |
| --------------------------- | --- | --------------------------------------------------------------------------------------- |
| RP2350 "mini zero"          | 1   | Pro Micro-footprint clone, 29 GPIO broken out                                           |
| Happymodel SE0802 19000KV   | 4   | brushless motor, matches Mobula7 spec                                                   |
| MX-5A                       | 4   | individual 1S ESC, BLHeli_S ("BLS" in listing), one per motor                           |
| ICM-42688                   | 1   |                                                                                         |
| Happymodel Nano ELRS EP2    | 1   | ELRS receiver, CRSF over UART - pairs with the RadioMaster Pocket's built-in ELRS radio |
| 1S LiPo battery             | 1   |                                                                                         |
| TPS63802 buck-boost module  | 1   | 1S -> 5V, powers RP2350 + EP2 - see Power section below                                 |
| 3d printed frame in stl dir | 1   | ~70mm wheelbase, 40mm props                                                             |

## Status

- [x] single motor spins via standard servo-PWM on the bench (superseded, see below)
- [x] 4 of 4 motors spin via Oneshot125 on the bench (GPIO10/11/12/13)
- [x] TPS63802 boost converter + EP2 wired up, whole system (RP2350 + motors) runs and arms/spins purely off battery, no USB - confirms the VSYS/power decision above works in practice
- [x] EP2 bound to the RadioMaster Pocket (solid LED) - RF link confirmed working end to end
- [x] all 4 motors + mixer (reusing `flight_core::mixer`)
- [x] IMU + fusion (reusing `flight_core::flight::fusion`)
- [x] DShot via PIO
- [ ] tune PID values

## Power

Two separate power domains:

- **Motors/ESCs**: direct off the 1S battery, unregulated - no boost converter in this path. Each MX-5A's power pads go straight to battery+/-, same raw-rail topology the brushed-motor build used minus the MOSFETs.
- **RP2350 + EP2 receiver**: 1S battery -> TPS63802 buck-boost module (5V output, switch to something like [openBEC](https://github.com/leshow/openBEC) if you're doing higher voltages or current supply) -> RP2350's `VSYS` pin and the EP2's `+5V` pad, off the same boosted rail. Not `VBUS` - that's raw USB pass-through only, unavailable once flying off battery.

All grounds - battery, ESCs, RP2350, EP2, boost converter - share one common reference.

## Boards

One binary per board. Pins live in `src/boards/`, wiring them up happens in `src/bin/`.

| Binary      | Board                                                                                              |
| ----------- | -------------------------------------------------------------------------------------------------- |
| `libre_fc`  | [libreFC](https://github.com/leshow/libreFC) rev 0.1, `add_osd` branch. Not tested on hardware yet |
| `mini_zero` | the quad described above                                                                           |

Flash the binary that matches your board, the wrong one can drive pins against other outputs. On libreFC, check the motor order with props off.

## Setup and Sensors

Use matching firmware and configurator builds. With the propellers removed,
connect over USB and keep the board still during startup. Setup shows a
25 Hz orientation preview, board details and the receiver inputs used for
arming. Check that the cyan end follows the nose and that tilting each side
moves the model the same way. **Zero yaw** changes only the displayed heading.
There is no absolute heading reference. The preview starts a new relative
heading after an interruption.

Sensors plots the corrected gyro in deg/s and unfiltered acceleration in g.
The footer shows acceleration magnitude and the three startup gyro offsets.
Pause freezes the graphs. Toggle axes, choose a time window per chart or
hover for values. The preview samples up to 50 times a second from a 1 kHz
IMU. It can miss vibration and fast transients.

The IMU preview runs only in configuration mode, with a separate attitude
estimate. Sampling stops after 150 ms without a request once calibrated.
History lives on the desktop. No IMU or receiver is required for motor
setup. A board without IMU telemetry still shows basic connection details.
SWD logging remains available in flight mode.

## Receiver tab

Use matching firmware and configurator builds. Connect a CRSF receiver to
UART RX (GP1 on Mini Zero, GP5 on libreFC) with a common ground. An IMU and
ESC are optional for this view. The Receiver tab becomes available when the
firmware advertises receiver telemetry.

The tab shows the AETR inputs used by flight, in percent, and AUX1-4 switch
positions. The arm switch is an input only. Configuration mode prevents
arming. The display distinguishes waiting for a first CRSF frame, losing the
radio signal (500 ms), and waiting for a USB reply.

While visible, the tab requests up to 25 snapshots per second from the
existing controls watch. Pause stops requests and freezes the time axis.
History stays on the desktop. Choose a 3, 5 or 10 second window, toggle a
trace by name or hover to inspect a sample. This is a live preview and
does not record flight logs.

## Motors tab

The normal `mini_zero` build supports USB motor setup with no IMU or receiver.
Start the app from the repository root with `just config` or
`cargo run -p configurator`, connect and select **Motors**.
Use matching firmware and configurator builds. Both report protocol v1,
but earlier development builds used different USB messages.

1. Remove propellers and secure the motors. Keep ESC power disconnected
   while wiring. Power the Mini over USB. Wire GP10, GP11, GP12 and GP13 to
   libreESC inputs 1, 2, 3 and 4 respectively and connect common ground.
   Power the ESC separately at its battery pads within its rated range.
2. Select a circle, acknowledge propeller removal and hold **Hold to spin**.
   Only the selected output receives idle throttle. Release to stop. Escape,
   leaving the tab and focus loss also cancel the test. The board cuts the
   command after 200 ms without a fresh hold or 2 s per press.
3. Looking down with the nose forward, assign the observed pad to each
   corner. Picking an occupied pad swaps the two assignments. For libreESC
   v0.2 with signals on the left, expect 2, 1, 4, 3 in FL, FR, RL, RR order.
   The Mini starts with 1, 2, 3, 4 to preserve its original wiring.
4. Props in/out selects target arrows and the flight mixer's yaw sign.
   Check each actual rotation by sight. Wait for a complete stop before
   **Normal** or **Reverse**. These set Bluejay's direction relative to the
   motor wiring. Test again, then **Save direction to ESC** on that pad.
   DShot300 sends commands without readback. Power cycle and verify.
5. **Save layout and yaw** writes the board's settings. Disconnect to reboot
   and check the layout and motor order again with props removed.

## Flight modes

**AUX2 (CH6 / SB) selects the mode, including while armed.** Check the
channel in Receiver before arming. AUX1 still controls arming.

| AUX2          | Mode  | Roll and pitch                                                    |
| ------------- | ----- | ----------------------------------------------------------------- |
| Low or middle | Angle | Center the sticks to level the quad                               |
| High          | Acro  | Center the sticks to request zero rotation, with no self-leveling |

Acro roll and pitch use Betaflight's [Actual Rates curve](https://github.com/betaflight/betaflight/blob/2026.12.2/src/main/fc/rc.c#L208-L217)
with the [default profile](https://github.com/betaflight/betaflight/blob/2026.12.2/src/main/fc/controlrate_profile.c#L44-L53)
of 70 center sensitivity, 670 deg/s maximum and zero expo. The curve is
still nonlinear. Half stick requests 185 deg/s. The [Rates tab](#rates)
previews the same [curve](../flight-core/src/flight/rates.rs) as the flight loop.

Yaw keeps its linear 180 deg/s maximum and 10% center deadband in both
modes. The deadband ignores small stick offsets. Gyro bias is handled
separately during startup. Switching back to Angle
immediately commands a correction toward the requested tilt, which can
be abrupt if the quad is steeply banked.

## Rates

Remove the propellers, connect over USB and open **Rates**. The tab
requires firmware that reports rates. The preview works without an IMU
or receiver. Each axis has its own Acro settings.

| Setting |   Default | Effect                                                 |
| ------- | --------: | ------------------------------------------------------ |
| Center  |  70 deg/s | Sets the slope near neutral, from zero to the max rate |
| Max     | 670 deg/s | Target at full stick, adjustable from 1 to 2000 deg/s  |
| Expo    |        0% | Increase up to 100% to soften mid-stick response       |

The graph shows roll as a solid line and pitch as a dashed line. Opposite
stick travel gives the same rate in the other direction. These settings
leave Angle leveling and yaw unchanged. The allowed range does not imply
the quad can track every requested rate.

**Throttle limit** scales the pilot's throttle command in both modes.
At 60%, half stick sends 30% to the mixer. Individual motors can exceed
the limit during stabilization. **Even 0% can spin motors.** Disarm to
stop them. The separate Motors tab tests are unaffected.

The saved limit defaults to 100%. A build with `THROTTLE_CAP=60` enforces
a 60% ceiling. The lower of the two percentages applies. The tab shows
the effective limit when the firmware ceiling is below 100%. Build flags
are not stored in flash. If you previously relied on a build flag, keep
it when flashing the upgrade until you save and verify the desired limit.

**Save to board** saves only this tab. Stop any motor tests first. Wait for
confirmation, disconnect to reboot and reconnect to check the values.
**Revert** restores the board settings and **Defaults** resets the draft.

## PID tuning

Remove the propellers, connect over USB and open **PID tuning**. The tab
becomes available when the board reports its settings. An IMU and receiver
are optional for editing.

Drag a value or click it to type. The rate controller takes rad/s and
outputs normalized mixer corrections. The I limit caps the contribution
from the integral on each axis.

| Axis  |    Kp |    Ki |       Kd | I limit |
| ----- | ----: | ----: | -------: | ------: |
| Roll  | 0.080 | 1.120 | 0.001000 |   0.300 |
| Pitch | 0.080 | 1.180 | 0.001000 |   0.300 |
| Yaw   | 0.100 | 0.060 |        0 |   0.018 |

In Angle mode, level gain defaults to 3.00 and max tilt to 25 degrees. From level,
full roll or pitch stick requests 75 deg/s with these defaults. Yaw
stick controls rate directly. The configurator and firmware accept Kp
0.001-0.300, Ki 0-5, Kd 0-0.010, I limit 0-0.500, level gain 0.10-10
and tilt 1-60 degrees. These are input limits. Even accepted values can
make the quad unstable.

Select an axis to compare P, I and D on a fixed 500 ms synthetic gyro
trace. The desktop runs the controller math at 1 kHz. The plot cannot
predict stability, motor heating or actual flight performance.

**Defaults** loads the values above into the editor. **Revert** restores
the board values. **Save to board** writes only when the board is in
config mode and motor testing has stopped. Wait for confirmation, then
disconnect to reboot. Reconnect to verify the gains and motor mapping
before flight. Unsaved edits disappear on disconnect.

## Board settings storage

On connection, the board reports whether it can save settings and its
build-time throttle cap in the USB `Hello` message. Both remain fixed for
the session. All USB frames fit in 64 bytes.

Each explicit save alternates between two reserved 4 KiB sectors at
0x1FE000 and 0x1FF000. Each 64-byte v1 record contains the board type,
generation, motor layout, PID settings, rates and throttle limit. Saving
one group preserves the others. The firmware checks the contents and
CRC-16/CCITT-FALSE after writing and before confirming the save.

Boot selects the newest valid record for this board. Records with an
unknown format, invalid CRC or out-of-range settings are skipped. With
no valid copy, the board uses its original motor order and default gains
and rates, including 100% throttle subject to the firmware cap.

The RP2354A build enables this storage by default. On a Mini, verify the
installed flash is at least 2 MiB and those sectors are free before enabling
it with `just flash-usb mini_zero --features mini_flash_2m` or, from
`firmware/`, `cargo flash-usb --bin mini_zero --features mini_flash_2m`. Without
that feature, layout, PID and Rates edits stay in the app and erase is
disabled. Individual spin tests and Bluejay direction saves work with
either build.

### Erase board settings

Remove props, connect and stop any motor test. In **Setup**, select
**Erase board settings**, then **Erase and reboot**. This discards any
unsaved edits and clears both copies of all board settings. It leaves the
firmware and ESC settings intact, including ESC rotation directions.

Keep USB connected. The firmware erases the older copy first and verifies
every byte in both sectors. Once confirmed, the configurator disconnects
and requests a reboot. After a failure or power loss, a previous copy may
still load. Reconnect and check the motor mapping, directions, gains,
rates and throttle limit before arming.

## Arming

Keep the board still at power-up. During ESC initialization, the firmware measures
gyro bias over 1,250 samples at 1 kHz. It retries a full window if any axis has
a standard deviation or absolute mean above 2.93 deg/s. Motor stop continues
during retries. Flight requires a successful calibration. The offsets live in
RAM until reboot and are subtracted before fusion and rate control. A slow
steady turn can still be learned as bias. Yaw remains relative.

**Arming immediately commands idle on all four motors.** Remove props
for bench checks. Toggle the arm switch from off to on with throttle below
5%. A rejected high-throttle arm attempt requires another switch cycle.

Until throttle first reaches 5%, the motors receive equal idle commands.
After that, roll, pitch and yaw corrections stay active even at zero
throttle. Below 5% the integral terms clear, while P and D can still
raise motor speed above idle. **Disarm to stop the motors.**

A 500 ms loss of receiver frames disarms the quad. Once the link returns,
switch off and arm again at low throttle.

If the IMU FIFO overflows or a valid sample fails to arrive within 20 ms,
flight stops sending throttle and repeats the DShot motor stop command.
Recovering the IMU alone cannot restart the motors. Configuration mode
remains available. Reboot before attempting to fly again.

## Building

Use stable Rust and initialize the DShot submodule from the repository
root. The [workspace guide](../README.md) covers host tests and checks.

```sh
git submodule update --init
rustup target add thumbv8m.main-none-eabihf
```

With [just](https://github.com/casey/just), run the shortcuts from the root.
Replace `mini_zero` with `libre_fc` for the libreFC board. Use the flash
command for your connection.

```sh
just build                # build both boards
just size mini_zero       # show flash and ram usage
just flash-usb mini_zero  # usb in bootsel mode
just flash mini_zero      # swd and live logs
just attach mini_zero     # reattach logs without flashing
just reset                # reset over swd
```

Without just, run Cargo inside `firmware/` to load the target and runners.
Both flash aliases select the same `firmware` profile as the build.

```sh
cd firmware
cargo build --profile firmware
```

For USB, put the board in BOOTSEL mode and use
[picotool](https://github.com/raspberrypi/picotool).

```sh
cargo flash-usb --bin mini_zero
```

For SWD, connect the debug probe and use probe-rs for live `defmt` output.

```sh
cargo flash-probe --bin mini_zero
```

The ELF files are in `target/thumbv8m.main-none-eabihf/firmware/` under the
workspace root. For `just attach`, use the ELF that matches the running image.

### Setting up the debug probe

For a Raspberry Pi Debug Probe or other CMSIS-DAP-compatible probe:

1. Install `probe-rs`: `cargo install probe-rs-tools --locked`
2. Linux udev rules, so the probe is accessible without root:

   ```sh
   sudo curl -fsSL https://probe.rs/files/69-probe-rs.rules -o /etc/udev/rules.d/69-probe-rs.rules
   sudo udevadm control --reload
   sudo udevadm trigger
   ```

3. Wire it up: use the probe's **"D"** (debug/SWD) port, not "U" (that's a separate plain UART). Standard 3-pin JST-SH cable: orange → SWCLK, black → GND, yellow → SWDIO. This board's SWD pins are bare pads, not a proper JST-SH connector, so you'll want the JST-SH-to-0.1"-header (female) cable variant to land on them.
4. SWD carries no power - the RP2350 still needs its own USB cable connected separately for power, same as the BOOTSEL/picotool path. So two USB cables total: one to the RP2350, one to the probe itself.
5. Raspberry Pi Debug Probes need firmware ≥2.2.0 for `probe-rs` to talk to them (older units commonly ship below that). Update via the [debugprobe releases page](https://github.com/raspberrypi/debugprobe/releases/latest): hold the probe's own BOOTSEL button while plugging it into USB, then copy `debugprobe.uf2` onto the mounted drive.
6. Sanity check before flashing: `probe-rs list` should show the probe.

See `.cargo/config.toml` for the alias definitions.
