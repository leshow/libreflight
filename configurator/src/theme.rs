//! map the palette to the ui and let egui handle the rest

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, Frame, RichText, Stroke, TextStyle,
    Theme, Ui,
};

use crate::colors;

macro_rules! palette {
    ($($role:ident: ($light:expr, $dark:expr)),+ $(,)?) => {
        pub struct Palette {
            $(pub $role: Color32,)+
        }

        pub static LIGHT: Palette = Palette { $($role: $light,)+ };
        pub static DARK: Palette = Palette { $($role: $dark,)+ };
    };
}

// one column per language, a missing translation won't compile
macro_rules! ui_text {
    ($($name:ident: ($en:expr)),+ $(,)?) => { // add ($en:expr, $fr:expr)
        /// all the text in the ui
        pub struct Text {
            $(pub $name: &'static str,)+
        }

        static EN: Text = Text { $($name: $en,)+ };
        // static FR: Text = Text { $($name: $fr,)+ };
    };
}

ui_text! {
    // text             english
    connecting:         ("connecting..."),
    connected_to:       ("connected to"),
    connect:            ("connect"),
    disconnect:         ("disconnect"),
    disconnected:       ("disconnected"),
    no_boards_found:    ("no boards found"),
    pick_port:          ("pick a port"),
    port:               ("Port"),
    welcome:            ("Welcome to libreflight"),
    welcome_hint:       ("Plug in your board, then press Connect"),
}

palette! {
    // role                 light                 dark
    accent:            (colors::TEAL,          colors::CYAN),
    connected:         (colors::PINE_GREEN,    colors::GREEN),
    connecting:        (colors::OCHRE,         colors::AMBER),
    error:             (colors::BRICK_RED,     colors::CORAL),
    connect_button:    (colors::FOREST_GREEN,  colors::FOREST_GREEN),
    disconnect_button: (colors::BRICK_RED,     colors::BRICK_RED),
    button_text:       (colors::WHITE,         colors::WHITE),

    // axes match across setup, sensors and receiver
    roll:              (colors::TEAL,          colors::CYAN),
    pitch:             (colors::BURNT_ORANGE,  colors::APRICOT),
    yaw:               (colors::VIOLET,        colors::LAVENDER),
    throttle:          (colors::PINE_GREEN,    colors::GREEN),

    // quad preview
    background:        (colors::ICE_BLUE,      colors::MIDNIGHT_BLUE),
    grid:              (colors::MIST_BLUE,     colors::DARK_NAVY),
    motor:             (colors::DARK_SLATE,    colors::DARK_SLATE),
    arm:               (colors::STEEL_BLUE,    colors::BLUE_GRAY),
    lower_plate:       (colors::DARK_SLATE,    colors::SLATE),
    upper_plate:       (colors::BLUE_GRAY,     colors::STEEL_BLUE),
    rear_prop:         (colors::STEEL_BLUE,    colors::SILVER_BLUE),
    prop_cap:          (colors::WHITE,         colors::OFF_WHITE),
    nose_arrow:        (colors::WHITE,         colors::WHITE),
}

pub fn current(ui: &Ui) -> &'static Palette {
    // use the same resolved style as the surrounding widgets
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// languages the ui can be shown in
#[derive(Clone, Copy, PartialEq, Default, Debug, Eq)]
pub enum Lang {
    #[default]
    En,
}

impl Lang {
    /// the text for this language
    pub fn text(self) -> &'static Text {
        match self {
            Lang::En => &EN,
        }
    }
}

/// egui is a bit small by default, this scales text and spacing together
const ZOOM: f32 = 1.2;

const CARD_WIDTH: f32 = 220.0;
const PADDING: i8 = 12;

const SEMIBOLD: &str = "semibold";

/// set up both styles once so switching keeps the same fonts
pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_zoom_factor(ZOOM);
    for (mode, palette) in [(Theme::Light, &LIGHT), (Theme::Dark, &DARK)] {
        ctx.style_mut_of(mode, |style| {
            if let Some(heading) = style.text_styles.get_mut(&TextStyle::Heading) {
                heading.family = FontFamily::Name(SEMIBOLD.into());
            }
            let visuals = &mut style.visuals;
            // the default grey is hard to read
            visuals.widgets.noninteractive.fg_stroke.color = visuals.strong_text_color();
            let selection = &mut visuals.selection;
            selection.bg_fill = palette.accent.gamma_multiply(0.3); // see through, so text stays readable
            selection.stroke = Stroke::new(1.0, palette.accent);
        });
    }
}

// inter comes first, egui's own fonts fill in whatever it doesn't have
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let regular = FontData::from_static(include_bytes!("../assets/Inter-Regular.ttf"));
    let semibold = FontData::from_static(include_bytes!("../assets/Inter-SemiBold.ttf"));
    fonts.font_data.insert("inter".into(), Arc::new(regular));
    fonts.font_data.insert(SEMIBOLD.into(), Arc::new(semibold));

    let family = fonts.families.entry(FontFamily::Proportional).or_default();
    family.insert(0, "inter".into());
    let mut bold = family.clone();
    bold.insert(0, SEMIBOLD.into());
    fonts
        .families
        .insert(FontFamily::Name(SEMIBOLD.into()), bold);
    fonts
}

/// Bold text, egui's own `strong` only makes it brighter
pub fn bold(text: &str) -> RichText {
    RichText::new(text).family(FontFamily::Name(SEMIBOLD.into()))
}

/// background for the header and tabs
pub fn bar(ui: &Ui) -> Frame {
    content(ui).fill(ui.visuals().extreme_bg_color)
}

/// Background for the main area
pub fn content(ui: &Ui) -> Frame {
    Frame::central_panel(ui.style()).inner_margin(PADDING)
}

/// A titled box with some content in it
pub fn card<F: FnOnce(&mut Ui)>(ui: &mut Ui, title: &str, content: F) {
    let style = ui.style();
    let frame = Frame::group(style).inner_margin(PADDING);
    frame.fill(style.visuals.faint_bg_color).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(CARD_WIDTH);
            ui.label(bold(title).color(current(ui).accent));
            ui.separator();
            // so two cards can use the same ids inside
            ui.push_id(title, content);
        });
    });
}

#[cfg(test)]
mod tests {
    use eframe::egui::{self, Context, Theme, ThemePreference};

    #[test]
    fn custom_colors_follow_the_resolved_egui_style() {
        let ctx = Context::default();
        super::apply(&ctx);
        assert_eq!(ctx.options(|o| o.theme_preference), ThemePreference::System);
        for (system, palette) in [(Theme::Light, &super::LIGHT), (Theme::Dark, &super::DARK)] {
            let input = egui::RawInput {
                system_theme: Some(system),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                let current = super::current(ui);
                assert_eq!(current.accent, palette.accent);
                assert_eq!(current.background, palette.background);
                assert_eq!(current.pitch, palette.pitch);
                assert_eq!(ui.visuals().selection.stroke.color, palette.accent);
            });
            output.textures_delta.clear();
        }
    }
}
