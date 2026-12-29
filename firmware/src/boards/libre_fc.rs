//! libreFC rev 0.1 (RP2354A), add_osd branch

use embassy_rp::{
    bind_interrupts, dma,
    peripherals::{DMA_CH0, DMA_CH1, DMA_CH2, PIO0, UART1, USB},
    pio, uart, usb,
};

// motor pads M1-M4 are gpio 10-13. this order comes from the betaflight config in the libreFC
// readme and assumes the esc rc pads face left. check it with props off
// gpio 0-2 belong to the analog osd, leave them alone
libreflight::pins! {
    imu: Imu {
        spi: SPI0,
        sck: PIN_18,
        mosi: PIN_19,
        miso: PIN_16,
        cs: PIN_17,
        int1: PIN_8,
        tx_dma: DMA_CH1,
        rx_dma: DMA_CH2,
    }
    radio: Radio {
        core1: CORE1,
        uart: UART1,
        rx: PIN_5,
        dma: DMA_CH0,
    }
    motors: MotorPins {
        pio: PIO0,
        fl: PIN_11,
        fr: PIN_10,
        rl: PIN_13,
        rr: PIN_12,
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
    UART1_IRQ => uart::InterruptHandler<UART1>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>, dma::InterruptHandler<DMA_CH1>, dma::InterruptHandler<DMA_CH2>;
    USBCTRL_IRQ => usb::InterruptHandler<USB>;
    PIO0_IRQ_0 => pio::InterruptHandler<PIO0>;
});
