use egui::{vec2, Align, Color32, CursorIcon, Layout, Rounding, Stroke};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::theme::{family_medium, family_phosphor, Palette};
use crate::widgets;
use crate::widgets::icon::{self, Icon};

pub(crate) fn banner(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some((msg, is_error, tab)) = app.last_message.clone() else {
        return;
    };
    if tab != app.tab {
        return;
    }
    let accent = if is_error { palette.danger } else { palette.success };

    egui::Frame::none()
        .fill(palette.card_bg)
        .stroke(Stroke::new(1.0_f32, palette.border))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                widgets::status_dot(ui, accent, 8.0);
                ui.label(egui::RichText::new(&msg).size(13.0).color(palette.text_primary));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if banner_close_button(ui, palette) {
                        app.last_message = None;
                    }
                    if app.needs_operator_fix()
                        && ui.add_enabled(!app.busy, egui::Button::new(t!("banner.fix_permission"))).clicked()
                    {
                        app.dispatch(Action::GrantOperatorPermission);
                    }
                });
            });
        });
    ui.add_space(14.0);
}

pub(crate) fn warning_alert(ui: &mut egui::Ui, palette: &Palette, title: &str, body: &str, action: &str, enabled: bool) -> bool {
    let mut clicked = false;
    egui::Frame::none()
        .fill(palette.warning_soft)
        .stroke(Stroke::new(1.0_f32, palette.warning.gamma_multiply(0.55)))
        .rounding(Rounding::same(10.0))
        .inner_margin(egui::Margin::symmetric(14.0, 12.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                icon::paint(ui, Icon::Warning, palette.warning, palette.warning_soft, 20.0);
                ui.add_space(4.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    clicked = ui.add_enabled(enabled, egui::Button::new(action)).clicked();
                    ui.add_space(12.0);
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.label(egui::RichText::new(title).font(egui::FontId::new(13.5, family_medium())).color(palette.text_primary));
                        ui.add_space(2.0);
                        ui.label(egui::RichText::new(body).size(12.5).color(palette.text_secondary));
                    });
                });
            });
        });
    clicked
}

fn banner_close_button(ui: &mut egui::Ui, palette: &Palette) -> bool {
    let size = vec2(22.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if response.hovered() { palette.card_hover_bg } else { Color32::TRANSPARENT };
        ui.painter().rect_filled(rect, Rounding::same(6.0), bg);
        let icon_color = if response.hovered() { palette.text_primary } else { palette.text_muted };
        let icon_size = 11.0;
        let icon_rect = egui::Rect::from_center_size(rect.center(), vec2(icon_size, icon_size));
        let mut icon_ui = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
        icon::paint(&mut icon_ui, Icon::Close, icon_color, bg, icon_size);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.clicked()
}

pub(crate) fn pin_button(ui: &mut egui::Ui, palette: &Palette, pinned: bool, idle_color: Color32) -> egui::Response {
    let size = 16.0;
    let (rect, response) = ui.allocate_exact_size(vec2(size + 6.0, size + 6.0), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let color = if pinned { palette.warning } else { idle_color };
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, Icon::Star.glyph(), egui::FontId::new(size, family_phosphor()), color);
    }
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response.on_hover_text(if pinned { t!("common.unpin") } else { t!("common.pin") })
}

pub(crate) fn info_row(ui: &mut egui::Ui, palette: &Palette, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(egui::RichText::new(value).size(12.5).color(palette.text_primary));
        });
    });
    ui.add_space(2.0);
}

pub(crate) fn divider(ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(8.0);
    let rect = ui.available_rect_before_wrap();
    ui.painter().hline(rect.x_range(), rect.top(), Stroke::new(1.0_f32, palette.border));
    ui.add_space(8.0);
}

pub(crate) fn empty_state(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.with_layout(Layout::top_down(Align::Center), |ui| {
            ui.label(egui::RichText::new(text).color(palette.text_secondary));
        });
    });
}

pub(crate) fn toggle_row(
    ui: &mut egui::Ui,
    palette: &Palette,
    title: &str,
    subtitle: &str,
    help: Option<&str>,
    draw_control: impl FnOnce(&mut egui::Ui),
) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(egui::RichText::new(title).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
                if let Some(explanation) = help {
                    widgets::help_icon(ui, palette, explanation);
                }
            });
            ui.label(egui::RichText::new(subtitle).size(11.5).color(palette.text_secondary));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), draw_control);
    });
}

pub(crate) fn marker_row(ui: &mut egui::Ui, palette: &Palette, label: &str, color: Color32, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(egui::RichText::new(value).size(12.5).color(palette.text_primary));
            widgets::status_dot(ui, color, 7.0);
        });
    });
    ui.add_space(2.0);
}

pub(crate) fn card_title(ui: &mut egui::Ui, palette: &Palette, title: &str) {
    ui.label(egui::RichText::new(title).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
}

pub(crate) fn section_label(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.label(egui::RichText::new(label).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
    ui.add_space(4.0);
}
