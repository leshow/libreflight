//! RP2350 "mini zero" quad
#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_rp::{
    gpio::{Input, Level, Output, Pull},
    spi::Spi,
    uart::UartRx,
    usb::Driver,
    watchdog::Watchdog,
};
use embedded_hal_bus::spi::ExclusiveDevice;
use libreflight::{Board, Dshot, imu, motors, radio};

#[path = "../boards/mini_zero.rs"]
mod board;

use board::{Irqs, Pins};

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let Pins {
        imu,
        radio,
        motors,
        usb,
        system,
    } = Pins::new(embassy_rp::init(Default::default()));

    let spi = Spi::new(
        imu.spi,
        imu.sck,
        imu.mosi,
        imu.miso,
        imu.tx_dma,
        imu.rx_dma,
        Irqs,
        imu::spi_config(),
    );
    let cs = Output::new(imu.cs, Level::High);

    libreflight::run(
        Board {
            name: "mini_zero",
            imu: ExclusiveDevice::new_no_delay(spi, cs).unwrap(),
            int1: Input::new(imu.int1, Pull::None),
            dshot: Dshot::new(
                motors.pio,
                Irqs,
                motors.fl,
                motors.fr,
                motors.rl,
                motors.rr,
                motors::DSHOT_SPEED,
            ),
            watchdog: Watchdog::new(system.watchdog),
            core1: radio.core1,
            radio: move || UartRx::new(radio.uart, radio.rx, Irqs, radio.dma, radio::uart_config()),
            usb: move || Driver::new(usb.usb, Irqs),
        },
        libreflight::Flash::mini_zero(system.flash),
    )
    .await;
}
