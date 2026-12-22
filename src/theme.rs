use egui::{Color32, FontData, FontDefinitions, FontFamily, FontId, Rounding, Stroke};

pub const ACCENT_RGB: (u8, u8, u8) = (0x6D, 0x4A, 0xFF);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn toggled(self) -> Self {
        match self {
            Theme::Dark => Theme::Light,
            Theme::Light => Theme::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    pub fn from_label(s: &str) -> Self {
        if s == "light" {
            Theme::Light
        } else {
            Theme::Dark
        }
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub app_bg: Color32,
    pub sidebar_bg: Color32,
    pub card_bg: Color32,
    pub card_hover_bg: Color32,
    pub border: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_muted: Color32,
    pub accent: Color32,
    pub accent_soft: Color32,
    pub accent_contrast: Color32,
    pub success: Color32,
    pub danger: Color32,
    pub warning: Color32,
    pub warning_soft: Color32,
    pub disabled_bg: Color32,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            app_bg: Color32::from_rgb(0x16, 0x14, 0x1B),
            sidebar_bg: Color32::from_rgb(0x0E, 0x0D, 0x12),
            card_bg: Color32::from_rgb(0x1E, 0x1C, 0x25),
            card_hover_bg: Color32::from_rgb(0x27, 0x24, 0x30),
            border: Color32::from_rgb(0x40, 0x3B, 0x4D),
            text_primary: Color32::from_rgb(0xF3, 0xF1, 0xF7),
            text_secondary: Color32::from_rgb(0xA6, 0xA1, 0xB5),
            text_muted: Color32::from_rgb(0x72, 0x6D, 0x80),
            accent: Color32::from_rgb(ACCENT_RGB.0, ACCENT_RGB.1, ACCENT_RGB.2),
            accent_soft: Color32::from_rgba_unmultiplied(ACCENT_RGB.0, ACCENT_RGB.1, ACCENT_RGB.2, 0x30),
            accent_contrast: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            success: Color32::from_rgb(0x3D, 0xBE, 0x78),
            danger: Color32::from_rgb(0xF2, 0x6B, 0x75),
            warning: Color32::from_rgb(0xE8, 0xB3, 0x39),
            warning_soft: Color32::from_rgb(0x2E, 0x28, 0x26),
            disabled_bg: Color32::from_rgb(0x2A, 0x2A, 0x2A),
        }
    }

    pub fn light() -> Self {
        Self {
            app_bg: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            sidebar_bg: Color32::from_rgb(0xF6, 0xF5, 0xFA),
            card_bg: Color32::from_rgb(0xFB, 0xFA, 0xFD),
            card_hover_bg: Color32::from_rgb(0xEF, 0xED, 0xF7),
            border: Color32::from_rgb(0xD6, 0xD1, 0xE2),
            text_primary: Color32::from_rgb(0x1B, 0x1A, 0x1F),
            text_secondary: Color32::from_rgb(0x5E, 0x5A, 0x6B),
            text_muted: Color32::from_rgb(0x8B, 0x86, 0x9A),
            accent: Color32::from_rgb(ACCENT_RGB.0, ACCENT_RGB.1, ACCENT_RGB.2),
            accent_soft: Color32::from_rgba_unmultiplied(ACCENT_RGB.0, ACCENT_RGB.1, ACCENT_RGB.2, 0x1E),
            accent_contrast: Color32::from_rgb(0xFF, 0xFF, 0xFF),
            success: Color32::from_rgb(0x1F, 0x9D, 0x5C),
            danger: Color32::from_rgb(0xD2, 0x3C, 0x56),
            warning: Color32::from_rgb(0xAD, 0x7A, 0x0A),
            warning_soft: Color32::from_rgba_unmultiplied(0xE8, 0xB3, 0x39, 0x16),
            disabled_bg: Color32::from_rgb(0xD8, 0xD8, 0xD8),
        }
    }

    pub fn of(theme: Theme) -> Self {
        match theme {
            Theme::Dark => Self::dark(),
            Theme::Light => Self::light(),
        }
    }
}

pub const FONT_REGULAR: &str = "Inter-Regular";
pub const FONT_MEDIUM: &str = "Inter-Medium";
pub const FONT_SEMIBOLD: &str = "Inter-SemiBold";
pub const FONT_BOLD: &str = "Inter-Bold";

pub fn family_medium() -> FontFamily {
    FontFamily::Name(FONT_MEDIUM.into())
}

pub fn family_semibold() -> FontFamily {
    FontFamily::Name(FONT_SEMIBOLD.into())
}

pub fn family_bold() -> FontFamily {
    FontFamily::Name(FONT_BOLD.into())
}

// ! Keep Phosphor in its own family, never merged into `FontFamily::Proportional`
// as a fallback -- mixing its metrics with Inter's there corrupts ordinary text.
pub fn family_phosphor() -> FontFamily {
    FontFamily::Name(PHOSPHOR_FONT_KEY.into())
}

const PHOSPHOR_FONT_KEY: &str = "phosphor";

pub fn install_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    fonts.font_data.insert(
        FONT_REGULAR.to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")),
    );
    fonts.font_data.insert(
        FONT_MEDIUM.to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-Medium.ttf")),
    );
    fonts.font_data.insert(
        FONT_SEMIBOLD.to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")),
    );
    fonts.font_data.insert(
        FONT_BOLD.to_owned(),
        FontData::from_static(include_bytes!("../assets/fonts/Inter-Bold.ttf")),
    );

    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, FONT_REGULAR.to_owned());

    for (name, key) in [
        (family_medium(), FONT_MEDIUM),
        (family_semibold(), FONT_SEMIBOLD),
        (family_bold(), FONT_BOLD),
    ] {
        fonts.families.insert(name, vec![key.to_owned()]);
    }

    fonts.font_data.insert(PHOSPHOR_FONT_KEY.to_owned(), egui_phosphor::Variant::Regular.font_data());
    fonts.families.insert(family_phosphor(), vec![PHOSPHOR_FONT_KEY.to_owned()]);

    ctx.set_fonts(fonts);
}

pub fn apply(ctx: &egui::Context, theme: Theme, palette: &Palette) {
    let mut style = (*ctx.style()).clone();
    let v = &mut style.visuals;

    v.dark_mode = theme == Theme::Dark;
    v.override_text_color = Some(palette.text_primary);
    v.panel_fill = palette.app_bg;
    v.window_fill = palette.card_bg;
    v.extreme_bg_color = palette.sidebar_bg;
    v.faint_bg_color = palette.card_hover_bg;
    v.code_bg_color = palette.sidebar_bg;
    v.window_stroke = Stroke::new(1.0_f32, palette.border);
    v.window_rounding = Rounding::same(12.0);
    v.menu_rounding = Rounding::same(10.0);
    v.selection.bg_fill = palette.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, palette.accent);
    v.hyperlink_color = palette.accent;
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);

    let rounding = Rounding::same(8.0);

    v.widgets.noninteractive.bg_fill = palette.card_bg;
    v.widgets.noninteractive.weak_bg_fill = palette.disabled_bg;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, palette.text_secondary);
    v.widgets.noninteractive.rounding = rounding;

    v.widgets.inactive.bg_fill = palette.card_hover_bg;
    v.widgets.inactive.weak_bg_fill = palette.card_bg;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, palette.border);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    v.widgets.inactive.rounding = rounding;

    v.widgets.hovered.bg_fill = palette.accent_soft;
    v.widgets.hovered.weak_bg_fill = palette.accent_soft;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, palette.text_primary);
    v.widgets.hovered.rounding = rounding;

    v.widgets.active.bg_fill = palette.accent;
    v.widgets.active.weak_bg_fill = palette.accent;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, palette.accent_contrast);
    v.widgets.active.rounding = rounding;

    v.widgets.open.bg_fill = palette.accent;
    v.widgets.open.weak_bg_fill = palette.accent_soft;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, palette.accent);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, palette.accent_contrast);
    v.widgets.open.rounding = rounding;

    style.spacing.item_spacing = egui::vec2(10.0, 10.0);
    style.spacing.button_padding = egui::vec2(14.0, 8.0);
    style.spacing.indent = 18.0;
    style.spacing.menu_margin = egui::Margin::symmetric(12.0, 10.0);

    style.spacing.scroll = egui::style::ScrollStyle {
        bar_width: 8.0,
        bar_outer_margin: 2.0,
        bar_inner_margin: 6.0,
        handle_min_length: 24.0,
        ..egui::style::ScrollStyle::solid()
    };

    style.text_styles.insert(
        egui::TextStyle::Heading,
        FontId::new(21.0, family_semibold()),
    );
    style.text_styles.insert(
        egui::TextStyle::Button,
        FontId::new(14.0, family_medium()),
    );
    style
        .text_styles
        .insert(egui::TextStyle::Body, FontId::new(14.0, FontFamily::Proportional));
    style
        .text_styles
        .insert(egui::TextStyle::Small, FontId::new(12.0, FontFamily::Proportional));

    ctx.set_style(style);
}
