//! RP2350 "mini zero" quad

use embassy_rp::{
    bind_interrupts, dma,
    peripherals::{DMA_CH0, DMA_CH1, DMA_CH2, PIO0, UART0, USB},
    pio, uart, usb,
};

libreflight::pins! {
    imu: Imu {
        spi: SPI0,
        sck: PIN_2,
        mosi: PIN_3,
        miso: PIN_4,
        cs: PIN_5,
        int1: PIN_6,
        tx_dma: DMA_CH1,
        rx_dma: DMA_CH2,
    }
    radio: Radio {
        core1: CORE1,
        uart: UART0,
        rx: PIN_1,
        dma: DMA_CH0,
    }
    motors: MotorPins {
        pio: PIO0,
        fl: PIN_10,
        fr: PIN_11,
        rl: PIN_12,
        rr: PIN_13,
    }
    usb: Usb {
        usb: USB,
    }
    system: System {
        watchdog: WATCHDOG,
        flash: FLASH,
    }
}

// keep these in step with the uart, dma, pio and usb picked above
bind_interrupts!(pub struct Irqs {
    UART0_IRQ => uart::InterruptHandler<UART0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>, dma::InterruptHandler<DMA_CH2>;
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
});
