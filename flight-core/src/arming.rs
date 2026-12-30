//! decides when the motors are allowed to arm

/// throttle below this counts as low
pub const MIN_THROTTLE: f32 = 0.05;

/// what the pilot is asking for right now
#[derive(Clone, Copy, Debug)]
pub struct ArmInput {
    /// arm switch position
    pub switch: bool,
    /// throttle stick, 0.0 to 1.0
    pub throttle: f32,
}

/// Blocks arming until the switch has been seen off since boot and the throttle is low
#[derive(Debug, Default)]
pub struct ArmGate {
    armed: bool,
    seen_off: bool,
}

impl ArmGate {
    /// Call every tick, with `None` when the radio link is stale. Returns true while armed
    pub fn update(&mut self, input: Option<ArmInput>) -> bool {
        self.armed = match input {
            Some(input) if input.switch => {
                // throttle only matters for arming, not for staying armed
                self.armed || (self.seen_off && input.throttle < MIN_THROTTLE)
            }
            Some(_) => {
                self.seen_off = true;
                false
            }
            // link lost
            None => false,
        };
        self.armed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(switch: bool, throttle: f32) -> Option<ArmInput> {
        Some(ArmInput { switch, throttle })
    }

    #[test]
    fn switch_on_at_boot_does_not_arm() {
        let mut gate = ArmGate::default();
        assert!(!gate.update(None));
        assert!(!gate.update(input(true, 0.0)));
        assert!(!gate.update(input(false, 0.0)));
        assert!(gate.update(input(true, 0.0)));
    }

    #[test]
    fn high_throttle_does_not_arm() {
        let mut gate = ArmGate::default();
        gate.update(input(false, 0.5));
        assert!(!gate.update(input(true, 0.5)));
        assert!(!gate.update(input(true, MIN_THROTTLE)));
        assert!(gate.update(input(true, 0.0)));
    }

    #[test]
    fn stays_armed_with_throttle_up_until_switched_off() {
        let mut gate = ArmGate::default();
        gate.update(input(false, 0.0));
        gate.update(input(true, 0.0));
        assert!(gate.update(input(true, 1.0)));
        assert!(!gate.update(input(false, 1.0)));
    }

    #[test]
    fn lost_link_disarms_and_needs_low_throttle_again() {
        let mut gate = ArmGate::default();
        gate.update(input(false, 0.0));
        gate.update(input(true, 0.0));
        assert!(!gate.update(None));
        assert!(!gate.update(input(true, 0.5)));
        assert!(gate.update(input(true, 0.0)));
    }
}
