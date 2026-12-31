//! stick response before the rate pid
//! see applyActualRates in betaflight 2026.12.2, src/main/fc/rc.c

use protocol::ActualRates;

/// coefficients for one axis, computed once before the flight loop
pub struct Curve {
    center: f32,
    extra: f32,
    expo: f32,
}

impl From<ActualRates> for Curve {
    fn from(axis: ActualRates) -> Self {
        // slope at center in deg/s per unit of stick travel
        let center = f32::from(axis.center_dps);
        // only the remaining rate comes from the curve, 600 deg/s by default
        let extra = f32::from(axis.max_dps) - center;
        // convert percent to a blend from zero to one
        let expo = f32::from(axis.expo_pct) / 100.0;
        Self {
            center,
            extra,
            expo,
        }
    }
}

impl Curve {
    /// convert normalized stick travel to a signed target rate in rad/s
    pub fn rate(&self, stick: f32) -> f32 {
        // keep the input in range before raising it to a power
        let stick = stick.clamp(-1.0, 1.0);
        // the linear part gives fine control near center
        let linear = self.center * stick;

        // build the fifth power with multiplies so negative inputs stay negative
        let squared = stick * stick;
        let fifth = squared * squared * stick;
        // blend the raw stick and its fifth power using the expo setting
        let shaped = (1.0 - self.expo) * stick + self.expo * fifth;
        // weight by travel so even zero expo gives a signed quadratic curve
        let curve = stick.abs() * shaped;
        // at half stick the default curve gives 35 + 150 = 185 deg/s
        let degrees_per_second = linear + self.extra * curve;
        // the gyro and the rate pid both use radians per second
        degrees_per_second.to_radians()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn default_actual_rates_match_betaflight_in_both_directions() {
        let curve = Curve::from(ActualRates::default());
        // expected values in deg/s for center 70, max 670 and zero expo
        for (stick, expected) in [
            (0.0, 0.0),
            (0.01, 0.76),
            (0.1, 13.0),
            (0.25, 55.0),
            (0.5, 185.0),
            (0.75, 390.0),
            (1.0, 670.0),
        ] {
            // check both signs to catch a lost direction in the curved part
            for sign in [-1.0, 1.0] {
                let input = sign * stick;
                let rate = curve.rate(input).to_degrees();
                assert!(
                    (rate - sign * expected).abs() < 0.001,
                    "stick {input} gave {rate} deg/s"
                );
            }
        }
    }

    #[test]
    fn extra_stick_travel_stops_at_full_rate() {
        let curve = Curve::from(ActualRates::default());
        // extended transmitter endpoints must stay within the requested rate
        for sign in [-1.0, 1.0] {
            assert_eq!(curve.rate(sign * 1.1), curve.rate(sign));
        }
    }

    #[test]
    fn expo_changes_mid_stick_without_changing_full_stick() {
        for (expo_pct, half_rate) in [(0, 250.), (50, 156.25), (100, 62.5)] {
            let curve = Curve::from(ActualRates {
                center_dps: 100,
                max_dps: 900,
                expo_pct,
            });
            for (stick, expected) in [(0., 0.), (0.5, half_rate), (1., 900.)] {
                for sign in [-1., 1.] {
                    let rate = curve.rate(stick * sign).to_degrees();
                    assert!((rate - expected * sign).abs() < 0.001);
                }
            }
        }
    }
}
