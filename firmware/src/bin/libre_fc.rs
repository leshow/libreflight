//! libreFC rev 0.1 (RP2354A), add_osd branch
#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_rp::{
    gpio::{Input, Level, Output, Pull},
    spi::Spi,
    uart::UartRx,
};
use embedded_hal_bus::spi::ExclusiveDevice;
use libreflight::{Board, Dshot, imu, radio};

#[path = "../boards/libre_fc.rs"]
mod board;

use board::{Irqs, Pins};

#[embassy_executor::main]
async fn main(_spawner: Spawner) {
    let Pins { imu, radio, motors } = Pins::new(embassy_rp::init(Default::default()));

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

    libreflight::run(Board {
        imu: ExclusiveDevice::new_no_delay(spi, cs).unwrap(),
        int1: Input::new(imu.int1, Pull::None),
        dshot: Dshot::new(
            motors.pio,
            Irqs,
            motors.fl,
            motors.fr,
            motors.rl,
            motors.rr,
            libreflight::motors::DSHOT_SPEED,
        ),
        core1: radio.core1,
        radio: move || UartRx::new(radio.uart, radio.rx, Irqs, radio.dma, radio::uart_config()),
    })
    .await;
}
