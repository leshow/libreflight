//! colors that mean something, everything else is egui's dark theme

use std::sync::Arc;

use eframe::egui::{
    Color32, Context, FontData, FontDefinitions, FontFamily, Frame, RichText, Stroke, TextStyle,
    Theme, Ui,
};

/// titles and whatever is selected
pub const ACCENT: Color32 = Color32::from_rgb(0x40, 0xB8, 0xD0);

/// status color while connected
pub const CONNECTED: Color32 = Color32::from_rgb(0x54, 0xBE, 0x6C);
/// status color while waiting for the board
pub const CONNECTING: Color32 = Color32::from_rgb(0xEE, 0xB2, 0x42);
/// status color when something went wrong
pub const ERROR: Color32 = Color32::from_rgb(0xF0, 0x70, 0x68);

/// button fill, dark enough for white text
pub const CONNECT_BUTTON: Color32 = Color32::from_rgb(0x24, 0x7E, 0x3E);
/// button fill, dark enough for white text
pub const DISCONNECT_BUTTON: Color32 = Color32::from_rgb(0xB2, 0x34, 0x30);

/// egui is a bit small by default, this scales text and spacing together
const ZOOM: f32 = 1.2;

const CARD_WIDTH: f32 = 220.0;
const PADDING: i8 = 12;

const SEMIBOLD: &str = "semibold";

/// Sets up the look, call it once at startup
pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_theme(Theme::Dark);
    ctx.set_zoom_factor(ZOOM);
    ctx.style_mut_of(Theme::Dark, |style| {
        if let Some(heading) = style.text_styles.get_mut(&TextStyle::Heading) {
            heading.family = FontFamily::Name(SEMIBOLD.into());
        }
        let visuals = &mut style.visuals;
        // the default grey is hard to read
        visuals.widgets.noninteractive.fg_stroke.color = visuals.strong_text_color();
        let selection = &mut visuals.selection;
        selection.bg_fill = ACCENT.gamma_multiply(0.3); // see through, so text stays readable
        selection.stroke = Stroke::new(1.0, ACCENT);
    });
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

/// Background for the header and tabs, darker than the content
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
            ui.label(bold(title).color(ACCENT));
            ui.separator();
            // so two cards can use the same ids inside
            ui.push_id(title, content);
        });
    });
}
