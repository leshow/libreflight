//! colors

use eframe::egui::Color32;

/// color scheme
pub struct Colors {
    pub background: Color32,
    pub surface: Color32,
    pub line: Color32,
    pub foreground: Color32,
    pub muted: Color32,
    pub accent: Color32,
    pub red: Color32,
    pub green: Color32,
    pub yellow: Color32,
    pub orange: Color32,
    pub purple: Color32,
}

/// light and dark versions of the same theme
pub struct ColorTheme {
    pub light: Colors,
    pub dark: Colors,
}

macro_rules! themes {
    ($($name:ident { $($color:ident: ($light:literal, $dark:literal)),+ $(,)? })+) => {
        $(pub static $name: ColorTheme = ColorTheme {
            light: Colors { $($color: hex($light),)+ },
            dark: Colors { $($color: hex($dark),)+ },
        };)+
    };
}

themes! {
    AYU {
        // color     light     dark
        background: (0xf8f9fa, 0x10141c),
        surface:    (0xebeef0, 0x1b1f29),
        line:       (0xc9d1d9, 0x2f3644),
        foreground: (0x3d4248, 0xbfbdb6),
        muted:      (0x626b78, 0x7f899c),
        accent:     (0x17719f, 0x59c2ff),
        red:        (0xb94040, 0xd95757),
        green:      (0x577400, 0xaad94c),
        yellow:     (0x8d6200, 0xffb454),
        orange:     (0xa25620, 0xff8f40),
        purple:     (0x7c5d9b, 0xd2a6ff),
    }
}

/// turn 0xrrggbb into a color
pub const fn hex(rgb: u32) -> Color32 {
    let [_, red, green, blue] = rgb.to_be_bytes();
    Color32::from_rgb(red, green, blue)
}
