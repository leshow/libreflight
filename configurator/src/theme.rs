//! map the palette to the ui

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, Frame, RichText, Stroke, TextStyle,
    Theme, Ui,
};

use crate::colors::{AYU, Colors, hex};

macro_rules! palette {
    ($theme:ident => $($role:ident: $color:expr),+ $(,)?) => {
        pub struct Palette {
            $(pub $role: Color32,)+
        }

        impl Palette {
            const fn new($theme: &Colors) -> Self {
                Self { $($role: $color,)+ }
            }
        }
    };
}

palette! { theme =>
    text:              theme.foreground,
    weak_text:         theme.muted,
    accent:            theme.accent,
    connected:         theme.green,
    connecting:        theme.yellow,
    error:             theme.red,
    connect_button:    theme.green,
    disconnect_button: theme.red,
    button_text:       theme.background,
    background:        theme.background,
    surface:           theme.surface,

    // axes match across setup, sensors and receiver
    roll:              theme.accent,
    pitch:             theme.orange,
    yaw:               theme.purple,
    throttle:          theme.green,

    // quad preview
    grid:              theme.line,
    rear_prop:         theme.muted,
    prop_cap:          theme.foreground,

    // these stay the same in light and dark
    motor:             hex(0x414f62),
    arm:               hex(0x526781),
    lower_plate:       hex(0x45586f),
    upper_plate:       hex(0x5f7994),
    nose_arrow:        Color32::WHITE,
}

pub static LIGHT: Palette = Palette::new(&AYU.light);
pub static DARK: Palette = Palette::new(&AYU.dark);

pub fn current(ui: &Ui) -> &'static Palette {
    // use the same resolved style as the surrounding widgets
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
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
            visuals.widgets.noninteractive.fg_stroke.color = palette.text;
            visuals.weak_text_color = Some(palette.weak_text);
            visuals.panel_fill = palette.background;
            visuals.window_fill = palette.background;
            // cards, then the header and tabs
            visuals.faint_bg_color = palette.surface;
            visuals.extreme_bg_color = palette.surface;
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
