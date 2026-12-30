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

/// only a fresh switch transition at low throttle can start the motors
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum ArmGate {
    #[default]
    Locked,
    Ready,
    Idle,
    Active,
}

impl ArmGate {
    pub fn is_armed(self) -> bool {
        matches!(self, Self::Idle | Self::Active)
    }

    /// pass none when the radio link is stale
    pub fn update(&mut self, input: Option<ArmInput>) -> bool {
        *self = match input {
            None => Self::Locked,
            Some(input) if !input.switch => Self::Ready,
            Some(input) => match *self {
                Self::Ready | Self::Idle if input.throttle < MIN_THROTTLE => Self::Idle,
                // once flying, a throttle dip must keep stabilization active
                Self::Idle | Self::Active => Self::Active,
                Self::Ready | Self::Locked => Self::Locked,
            },
        };
        self.is_armed()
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
        assert!(!gate.update(input(true, 0.0)));
        gate.update(input(false, 0.0));
        assert!(!gate.update(input(true, MIN_THROTTLE)));
        assert!(!gate.update(input(true, 0.0)));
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
    fn lost_link_requires_a_new_switch_cycle() {
        let mut gate = ArmGate::default();
        gate.update(input(false, 0.0));
        gate.update(input(true, 0.0));
        assert!(!gate.update(None));
        assert!(!gate.update(input(true, 0.5)));
        assert!(!gate.update(input(true, 0.0)));
        assert!(!gate.update(input(false, 0.0)));
        assert!(gate.update(input(true, 0.0)));
    }

    #[test]
    fn idle_only_until_first_throttle_up_per_arm() {
        let mut gate = ArmGate::default();
        for _ in 0..2 {
            assert!(!gate.update(input(false, 0.0)));
            assert!(gate.update(input(true, 0.0)));
            assert_eq!(gate, ArmGate::Idle);
            assert!(gate.update(input(true, 0.04)));
            assert_eq!(gate, ArmGate::Idle);
            assert!(gate.update(input(true, MIN_THROTTLE)));
            assert_eq!(gate, ArmGate::Active);
            assert!(gate.update(input(true, 0.0)));
            assert_eq!(gate, ArmGate::Active);
        }
        assert!(!gate.update(None));
        assert_eq!(gate, ArmGate::Locked);
    }
}
