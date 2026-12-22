use egui::{vec2, Align, Color32, CursorIcon, Layout, Rounding};
use rust_i18n::t;

use crate::app::{KitsuneApp, Tab};
use crate::theme::{family_medium, family_semibold, Palette, Theme};
use crate::widgets;
use crate::widgets::icon::{self, Icon};

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let header_height = 28.0_f32;
    let logo_texture = app.logo_texture.clone();
    ui.allocate_ui_with_layout(vec2(ui.available_width(), header_height), Layout::left_to_right(Align::Center), |ui| {
        ui.add(egui::Image::new(&logo_texture).fit_to_exact_size(vec2(20.0, 20.0)));
        ui.add_space(6.0);
        ui.label(egui::RichText::new("Kitsune").font(egui::FontId::new(17.0, family_semibold())).color(palette.text_primary));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            theme_toggle(app, ui, palette);
        });
    });
    ui.label(egui::RichText::new(format!("v{}", env!("CARGO_PKG_VERSION"))).size(11.0).color(palette.text_muted));

    ui.add_space(14.0);
    connection_card(app, ui, palette);
    ui.add_space(18.0);

    nav_item(app, ui, palette, Tab::Status, Icon::Status, &t!("nav.status"));
    nav_item(app, ui, palette, Tab::Peers, Icon::Peers, &t!("nav.peers"));
    nav_item(app, ui, palette, Tab::ExitNode, Icon::ExitNode, &t!("nav.exit_node"));
    nav_item(app, ui, palette, Tab::Sharing, Icon::Sharing, &t!("nav.sharing"));
    nav_item(app, ui, palette, Tab::Preferences, Icon::Preferences, &t!("nav.preferences"));
    nav_item(app, ui, palette, Tab::Accounts, Icon::Accounts, &t!("nav.accounts"));
    nav_item(app, ui, palette, Tab::Tailnet, Icon::Tailnet, &t!("nav.tailnet"));
    nav_item(app, ui, palette, Tab::Tools, Icon::Tools, &t!("nav.tools"));
    nav_item(app, ui, palette, Tab::Settings, Icon::Settings, &t!("nav.settings"));

    ui.add_space(20.0);
}

fn theme_toggle(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let size = vec2(28.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if response.hovered() { palette.card_hover_bg } else { palette.sidebar_bg };
        ui.painter().rect_filled(rect, Rounding::same(7.0), bg);
        let icon = if app.theme == Theme::Dark { Icon::Sun } else { Icon::Moon };
        let icon_size = 16.0;
        let icon_rect = egui::Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
        let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
        icon::paint(&mut icon_ui, icon, palette.text_secondary, bg, icon_size);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.on_hover_text(t!("sidebar.theme_toggle_hover")).clicked() {
        app.toggle_theme(ui.ctx());
    }
}

fn connection_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let running = app.connection_switch_on();
    let device = app.status.as_ref().map(|s| s.self_.display_name().to_owned()).unwrap_or_default();
    let account = app.profiles.iter().find(|p| p.selected).map(|p| p.display_name().to_owned());

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let switch_size = vec2(38.0, 21.0);
            let text_width = (ui.available_width() - switch_size.x - 10.0).max(0.0);
            ui.allocate_ui_with_layout(vec2(text_width, switch_size.y), Layout::top_down(Align::Min), |ui| {
                if !device.is_empty() {
                    ui.label(egui::RichText::new(&device).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
                }
                if let Some(account) = &account {
                    ui.add(
                        egui::Label::new(egui::RichText::new(account).size(11.0).color(palette.text_secondary))
                            .truncate(),
                    );
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_enabled_ui(!app.connecting, |ui| {
                    let mut on = running;
                    if widgets::toggle_switch(ui, palette, &mut on).changed() {
                        if on {
                            app.connect();
                        } else {
                            app.disconnect();
                        }
                    }
                });
            });
        });
    });
}

fn nav_item(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, tab: Tab, icon: Icon, label: &str) {
    let selected = app.tab == tab;
    let height = 38.0;
    let desired = vec2(ui.available_width(), height);
    let (rect, response) = ui.allocate_exact_size(desired, egui::Sense::click());
    let hovered = response.hovered();

    if ui.is_rect_visible(rect) {
        let bg = if selected {
            palette.accent
        } else if hovered {
            palette.card_hover_bg
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, Rounding::same(8.0), bg);

        let icon_color = if selected { palette.accent_contrast } else { palette.text_secondary };
        let icon_rect = egui::Rect::from_min_size(rect.min + vec2(10.0, (height - 18.0) / 2.0), vec2(18.0, 18.0));
        let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
        icon::paint(&mut icon_ui, icon, icon_color, bg, 18.0);

        let text_color = if selected { palette.accent_contrast } else { palette.text_primary };
        let font = if selected { family_medium() } else { egui::FontFamily::Proportional };
        ui.painter().text(
            rect.min + vec2(38.0, height / 2.0),
            egui::Align2::LEFT_CENTER,
            label,
            egui::FontId::new(13.5, font),
            text_color,
        );
    }

    if response.clicked() {
        app.tab = tab;
    }
    if hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
}
