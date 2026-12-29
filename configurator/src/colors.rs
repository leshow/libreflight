//! fixed colors for the configurator, with their roles in theme

use eframe::egui::Color32;

macro_rules! swatches {
    ($($name:ident: ($red:literal, $green:literal, $blue:literal)),+ $(,)?) => {
        $(pub const $name: Color32 = Color32::from_rgb($red, $green, $blue);)+
    };
}

swatches! {
    TEAL: (0, 94, 117),
    PINE_GREEN: (19, 100, 50),
    OCHRE: (126, 78, 0),
    BURNT_ORANGE: (154, 61, 0),
    VIOLET: (98, 57, 161),
    ICE_BLUE: (232, 241, 248),
    MIST_BLUE: (200, 215, 228),

    CYAN: (64, 184, 208),
    GREEN: (84, 190, 108),
    AMBER: (238, 178, 66),
    CORAL: (240, 112, 104),
    FOREST_GREEN: (36, 126, 62),
    BRICK_RED: (178, 52, 48),
    APRICOT: (255, 179, 106),
    LAVENDER: (187, 154, 250),

    MIDNIGHT_BLUE: (16, 23, 32),
    DARK_NAVY: (35, 49, 65),
    DARK_SLATE: (65, 79, 98),
    SLATE: (69, 88, 111),
    BLUE_GRAY: (82, 103, 129),
    STEEL_BLUE: (95, 121, 148),
    SILVER_BLUE: (185, 199, 216),
    OFF_WHITE: (246, 246, 246),
    WHITE: (255, 255, 255),
}
