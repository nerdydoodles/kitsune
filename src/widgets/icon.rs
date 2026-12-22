use egui::{vec2, Align2, Color32, FontId, Sense, Ui};

use crate::theme::family_phosphor;

#[derive(Clone, Copy)]
pub enum Icon {
    Status,
    Peers,
    ExitNode,
    Sharing,
    Preferences,
    Accounts,
    Tailnet,
    Tools,
    Sun,
    Moon,
    Close,
    WindowMinimize,
    WindowMaximize,
    Terminal,
    ChevronUp,
    ChevronDown,
    ChevronRight,
    Settings,
    Heart,
    Star,
    Warning,
}

impl Icon {
    pub fn glyph(self) -> &'static str {
        use egui_phosphor::regular as p;
        match self {
            Icon::Status => p::PULSE,
            Icon::Peers => p::USERS_THREE,
            Icon::ExitNode => p::ARROW_SQUARE_OUT,
            Icon::Sharing => p::SHARE_NETWORK,
            Icon::Preferences => p::SLIDERS_HORIZONTAL,
            Icon::Accounts => p::USER_CIRCLE,
            Icon::Tailnet => p::NETWORK,
            Icon::Tools => p::WRENCH,
            Icon::Sun => p::SUN,
            Icon::Moon => p::MOON,
            Icon::Close => p::X,
            Icon::WindowMinimize => p::MINUS,
            Icon::WindowMaximize => p::SQUARE,
            Icon::Terminal => p::TERMINAL_WINDOW,
            Icon::ChevronUp => p::CARET_UP,
            Icon::ChevronDown => p::CARET_DOWN,
            Icon::ChevronRight => p::CARET_RIGHT,
            Icon::Settings => p::GEAR_SIX,
            Icon::Heart => p::HEART,
            Icon::Star => p::STAR,
            Icon::Warning => p::WARNING,
        }
    }
}

pub fn paint(ui: &mut Ui, icon: Icon, color: Color32, _bg: Color32, size: f32) {
    let (rect, _response) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    if !ui.is_rect_visible(rect) {
        return;
    }
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        icon.glyph(),
        FontId::new(size, family_phosphor()),
        color,
    );
}
