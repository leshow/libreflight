use defmt::info;
use embassy_rp::gpio::Input;
use embassy_rp::spi::Config as SpiConfig;
use embassy_time::{Delay, Duration, Instant, Timer};
use embedded_hal_async::spi::SpiDevice;
use icm426xx::{Config, ICM42688, OutputDataRate};
use nalgebra::Vector3;

use flight_core::flight::sensors::{CALIBRATION_SAMPLES, GyroBias, GyroCalibration, ImuRead};

// about 20 samples at 1 khz
pub const READ_TIMEOUT: Duration = Duration::from_millis(20);

/// spi settings for the ICM42688
pub fn spi_config() -> SpiConfig {
    let mut config = SpiConfig::default();
    // 3MHz, under ICM42688's 24MHz SPI ceiling
    config.frequency = 3_000_000;
    config
}

pub struct Sensor<D> {
    driver: D,
}

impl<I> Sensor<ICM42688<I, icm426xx::Ready>>
where
    I: SpiDevice,
    I::Error: defmt::Format,
{
    /// init sensor
    pub async fn init(spi: I) -> Result<Self, icm426xx::Error<I::Error>> {
        // 1kHz read rate
        let imu_config = Config {
            rate: OutputDataRate::Hz1000,
            ..Default::default()
        };
        // initialize() soft-resets the sensor and checks WHO_AM_I internally (expects 0x47)
        let driver = ICM42688::new(spi).initialize(Delay, imu_config).await?;
        info!("ICM42688 init OK, WHO_AM_I matched");
        Ok(Self { driver })
    }

    // clear any latched fifo overflow before flushing old samples
    pub async fn reset_fifo(&mut self) -> Result<(), icm426xx::Error<I::Error>> {
        match self.driver.read_sample().await {
            Ok(_) | Err(icm426xx::Error::FifoOverflow) => {}
            Err(e) => return Err(e),
        }
        self.driver.reset_fifo().await.map_err(icm426xx::Error::Bus)
    }
}

impl<I: SpiDevice> ImuRead for Sensor<ICM42688<I, icm426xx::Ready>> {
    type Error = icm426xx::Error<I::Error>;

    async fn read(&mut self) -> Result<(Vector3<f32>, Vector3<f32>), Self::Error> {
        loop {
            // only loops on a "successful" empty read
            if let Some((data, _data_remaining)) = self.driver.read_sample().await?
                && let (Some(accel), Some(gyro)) = (data.accel, data.gyro)
            {
                return Ok((
                    Vector3::new(accel.0, accel.1, accel.2),
                    Vector3::new(gyro.0, gyro.1, gyro.2),
                ));
            }
        }
    }
}

type Raw<I> = Sensor<ICM42688<I, icm426xx::Ready>>;

pub struct Calibrated<I> {
    sensor: Raw<I>,
    bias: GyroBias,
}

impl<I: SpiDevice> ImuRead for Calibrated<I> {
    type Error = icm426xx::Error<I::Error>;

    async fn read(&mut self) -> Result<(Vector3<f32>, Vector3<f32>), Self::Error> {
        let (accel, gyro) = self.sensor.read().await?;
        Ok((accel, self.bias.correct(gyro)))
    }
}

impl<I: SpiDevice> Calibrated<I>
where
    I::Error: defmt::Format,
{
    // keep a single deadline across the interrupt, spi transfer and retries
    pub async fn next_sample(
        &mut self,
        int1: &mut Input<'_>,
        deadline: Instant,
    ) -> Option<(Vector3<f32>, Vector3<f32>)> {
        while Instant::now() < deadline {
            let read = async {
                int1.wait_for_high().await;
                self.read().await
            };
            match embassy_time::with_deadline(deadline, read).await {
                // a late read can win the race with the timer
                Ok(Ok(sample)) if Instant::now() < deadline => return Some(sample),
                Ok(Err(icm426xx::Error::Bus(_))) => continue,
                // fifo overflow means the samples are already stale
                _ => break,
            }
        }
        None
    }

    pub fn bias(&self) -> GyroBias {
        self.bias
    }

    pub async fn reset_fifo(&mut self) -> Result<(), icm426xx::Error<I::Error>> {
        self.sensor.reset_fifo().await
    }
}

pub enum State<I> {
    Missing,
    Pending(Raw<I>),
    Ready(Calibrated<I>),
}

impl<I: SpiDevice> State<I>
where
    I::Error: defmt::Format,
{
    pub async fn init(spi: I, int1: &mut Input<'_>) -> Self {
        match embassy_time::with_timeout(Duration::from_millis(500), Sensor::init(spi)).await {
            Ok(Ok(sensor)) => {
                Timer::after_millis(100).await;
                Self::Pending(sensor).calibrate(int1).await
            }
            Ok(Err(e)) => {
                defmt::error!("ICM42688 init failed: {}", e);
                Self::Missing
            }
            Err(_) => {
                defmt::error!("ICM42688 timeout");
                Self::Missing
            }
        }
    }

    // one bounded attempt, so a missing interrupt cannot block config mode
    pub async fn calibrate(self, int1: &mut Input<'_>) -> Self {
        let Self::Pending(mut sensor) = self else {
            return self;
        };
        let window = async {
            sensor.reset_fifo().await?;
            let mut cal = GyroCalibration::default();
            for _ in 0..CALIBRATION_SAMPLES {
                int1.wait_for_high().await;
                let (_, gyro) = sensor.read().await?;
                cal.push(gyro);
            }
            Ok::<_, icm426xx::Error<I::Error>>(cal.finish())
        };
        match embassy_time::with_timeout(Duration::from_millis(1600), window).await {
            Ok(Ok(Some(bias))) => {
                let v = bias.offset();
                info!("gyro bias rad/s: {} {} {}", v.x, v.y, v.z);
                return Self::Ready(Calibrated { sensor, bias });
            }
            Ok(Ok(None)) => defmt::warn!("gyro calibration: keep board still"),
            Ok(Err(e)) => defmt::error!("gyro calibration failed: {}", e),
            Err(_) => defmt::error!("gyro calibration timeout"),
        }
        Timer::after_millis(50).await;
        Self::Pending(sensor)
    }
}
