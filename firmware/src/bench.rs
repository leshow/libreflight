//! imu visualization

use defmt::{error, info};
use embassy_rp::gpio::Input;
use embassy_time::Instant;
use libs::flight::{
    fusion::{FusionBuilder, RAD_TO_DEG},
    sensors::ImuRead,
};

use crate::imu::{Sensor, State};

// live fusion dump
// it can be piped into `visualizer` the same way the esp32-s3 project does:
// `cargo flash-probe --features visualize | (cd ../visualizer && cargo run)`
//
pub async fn visualize<D>(
    imu: Sensor<icm426xx::ICM42688<D, icm426xx::Ready>>,
    mut int1: Input<'static>,
) where
    D: embedded_hal_async::spi::SpiDevice,
    D::Error: defmt::Format,
{
    let mut state = State::Pending(imu);
    while matches!(state, State::Pending(_)) {
        state = state.calibrate(&mut int1).await;
    }
    let State::Ready(mut imu) = state else { return };
    let mut fusion = FusionBuilder::new().icm42688().madgwick().build();
    let mut last = Instant::now();

    loop {
        // TODO: can try without wait_for_high if there are issues
        int1.wait_for_high().await;
        match imu.read().await {
            Ok((accel, gyro)) => {
                let now = Instant::now();
                let dt = now.duration_since(last).as_micros() as f32 / 1_000_000.0;
                last = now;

                let quat = fusion.update(dt, accel, gyro);
                let (roll, pitch, yaw) = quat.euler_angles();
                info!(
                    "roll: {}\u{b0} pitch: {}\u{b0} yaw: {}\u{b0}",
                    roll * RAD_TO_DEG,
                    pitch * RAD_TO_DEG,
                    yaw * RAD_TO_DEG
                );
            }
            Err(e) => error!("ICM42688 read_sample failed: {}", e),
        }
    }
}
