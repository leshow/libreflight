//! sampled only while setup or sensors is polling in config mode

use crate::{
    imu::State,
    usb::{IMU, IMU_REQUEST},
};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Instant, Timer};
use embedded_hal_async::spi::SpiDevice;
use libs::flight::{filters, fusion::FusionBuilder, sensors::ImuRead};
use nalgebra::Vector3;
use protocol::{Imu, ImuSample};

const G: f32 = 9.80665;
const IDLE: Duration = Duration::from_millis(150);

fn publish(data: Imu) {
    IMU.sender().send((data, Instant::now()));
}

fn scaled(v: Vector3<f32>, factor: f32) -> [i16; 3] {
    [v.x, v.y, v.z].map(|x| libm::roundf(x * factor) as i16)
}

pub(super) async fn run<D: SpiDevice>(mut state: State<D>, mut int1: Input<'static>)
where
    D::Error: defmt::Format,
{
    loop {
        let mut requested = IMU_REQUEST.wait().await;
        if requested.elapsed() >= IDLE {
            continue;
        }
        let mut sensor = match state {
            State::Missing => {
                publish(Imu::Missing);
                return;
            }
            State::Pending(_) => {
                publish(Imu::Calibrating);
                state = state.calibrate(&mut int1).await;
                continue;
            }
            State::Ready(sensor) => sensor,
        };
        let bias_mdps = scaled(sensor.bias().offset(), 1000.0_f32.to_degrees());
        let mut fusion = FusionBuilder::new().icm42688().madgwick().build();
        let mut filter = filters::Lpf3::new_two_pole(filters::ACCEL_LPF_HZ);
        let mut last = Instant::now();
        let mut sent = None;
        publish(Imu::Starting);

        let stream = async {
            sensor.reset_fifo().await.ok()?;
            while requested.elapsed() < IDLE {
                let read = async {
                    int1.wait_for_high().await;
                    sensor.read().await
                };
                let (accel, gyro) = embassy_time::with_timeout(Duration::from_millis(20), read)
                    .await
                    .ok()?
                    .ok()?;
                let now = Instant::now();
                let dt = now.duration_since(last).as_micros() as f32 * 1e-6;
                last = now;
                let filtered = filter.update(accel, dt);
                let gravity = if (filters::ACCEL_HEALTHY_MIN..=filters::ACCEL_HEALTHY_MAX)
                    .contains(&(filtered.norm() / G))
                {
                    filtered
                } else {
                    Vector3::zeros()
                };
                let q = fusion.update(dt, gravity, gyro);
                if let Some(at) = IMU_REQUEST.try_take() {
                    requested = at;
                }
                // limit cross-core copies and conversion to 100 hz
                if sent.is_none_or(|at| now.duration_since(at) >= Duration::from_millis(10)) {
                    if !q.coords.iter().all(|v| v.is_finite()) {
                        return None;
                    }
                    publish(Imu::Live(ImuSample {
                        attitude: [q.w, q.i, q.j, q.k]
                            .map(|v| libm::roundf(v * f32::from(i16::MAX)) as i16),
                        gyro_decidps: scaled(gyro, 10.0_f32.to_degrees()),
                        accel_mg: scaled(accel, 1000. / G),
                        bias_mdps,
                    }));
                    sent = Some(now);
                }
            }
            Some(())
        };
        if stream.await.is_none() {
            publish(Imu::Fault);
            Timer::after_millis(150).await;
        }
        state = State::Ready(sensor);
    }
}
