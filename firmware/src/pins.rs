//! macro for declaring a board's pins

/// Declares which peripherals a board uses, grouped by function. Makes a struct per group, plus
/// a `Pins` struct holding all of them. Using a pin twice is a compile error
#[macro_export]
macro_rules! pins {
    ($($group:ident: $ty:ident { $($name:ident: $pin:ident),* $(,)? })*) => {
        $(pub struct $ty {
            $(pub $name: embassy_rp::Peri<'static, embassy_rp::peripherals::$pin>),*
        })*

        pub struct Pins {
            $(pub $group: $ty),*
        }

        impl Pins {
            pub fn new(p: embassy_rp::Peripherals) -> Self {
                Self { $($group: $ty { $($name: p.$pin),* }),* }
            }
        }
    };
}
