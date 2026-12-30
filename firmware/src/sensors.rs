//! config mode only, usb asks for samples and reads the latest reply

use crate::{
    imu::{Calibrated, State},
    usb::{IMU, IMU_REQUEST},
};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Instant, Timer};
use embedded_hal_async::spi::SpiDevice;
use flight_core::flight::{
    fusion::RAD_TO_DEG,
    sensors::{AttitudeEstimator, ImuRead, ONE_G},
};
use nalgebra::{UnitQuaternion, Vector3};
use protocol::{Imu, ImuSample};

const IDLE: Duration = Duration::from_millis(150);
const READ_TIMEOUT: Duration = Duration::from_millis(20);
const PUBLISH_INTERVAL: Duration = Duration::from_millis(10);

fn publish(data: Imu) {
    IMU.sender().send((data, Instant::now()));
}

pub(super) async fn run<D: SpiDevice>(mut state: State<D>, mut int1: Input<'static>)
where
    D::Error: defmt::Format,
{
    loop {
        // stay asleep until setup or sensors asks for a preview
        let requested = IMU_REQUEST.wait().await;
        if requested.elapsed() >= IDLE {
            continue;
        }

        match &mut state {
            State::Missing => {
                publish(Imu::Missing);
                return;
            }
            State::Pending(_) => {
                // retry one window at a time while the tab is open
                publish(Imu::Calibrating);
                state = state.calibrate(&mut int1).await;
            }
            State::Ready(sensor) => {
                publish(Imu::Starting);
                if stream(sensor, &mut int1, requested).await.is_err() {
                    publish(Imu::Fault);
                    Timer::after(IDLE).await;
                }
            }
        }
    }
}

// a timeout, bad read or invalid attitude all restart the preview
struct SensorFault;

async fn stream<D: SpiDevice>(
    sensor: &mut Calibrated<D>,
    int1: &mut Input<'_>,
    mut last_request: Instant,
) -> Result<(), SensorFault>
where
    D::Error: defmt::Format,
{
    // discard samples from while the tab was closed
    sensor.reset_fifo().await.map_err(|_| SensorFault)?;
    let mut estimator = AttitudeEstimator::default();
    let bias_mdps = scaled(sensor.bias().offset(), RAD_TO_DEG * 1000.);
    let mut last_sample = Instant::now();
    let mut last_publish = None;

    while last_request.elapsed() < IDLE {
        // bound the wait for both the interrupt and the spi read
        let read = async {
            int1.wait_for_high().await;
            sensor.read().await
        };
        let Ok(Ok((accel, gyro))) = embassy_time::with_timeout(READ_TIMEOUT, read).await else {
            return Err(SensorFault);
        };

        // feed every sample to the same estimator flight uses
        let now = Instant::now();
        let dt = now.duration_since(last_sample).as_micros() as f32 / 1_000_000.;
        last_sample = now;
        let estimate = estimator.update(dt, accel, gyro);

        // each poll keeps the preview alive a little longer
        if let Some(at) = IMU_REQUEST.try_take() {
            last_request = at;
        }

        // cap cross-core copies at 100 hz while the imu runs at 1 khz
        if last_publish.is_some_and(|at| now.duration_since(at) < PUBLISH_INTERVAL) {
            continue;
        }
        let sample = snapshot(estimate.attitude, gyro, accel, bias_mdps)?;
        publish(Imu::Live(sample));
        last_publish = Some(now);
    }
    Ok(())
}

fn scaled(v: Vector3<f32>, factor: f32) -> [i16; 3] {
    [v.x, v.y, v.z].map(|x| libm::roundf(x * factor) as i16)
}

// pack the rotation and readings into one usb frame
fn snapshot(
    attitude: UnitQuaternion<f32>,
    gyro: Vector3<f32>,
    accel: Vector3<f32>,
    bias_mdps: [i16; 3],
) -> Result<ImuSample, SensorFault> {
    if !attitude.coords.iter().all(|v| v.is_finite()) {
        return Err(SensorFault);
    }
    // the app expects the scalar first
    let rotation = [attitude.w, attitude.i, attitude.j, attitude.k];
    Ok(ImuSample {
        attitude: rotation.map(|v| libm::roundf(v * f32::from(i16::MAX)) as i16),
        gyro_decidps: scaled(gyro, RAD_TO_DEG * 10.),
        // show the original accel so vibration stays visible
        accel_mg: scaled(accel, 1000. / ONE_G),
        bias_mdps,
    })
}
