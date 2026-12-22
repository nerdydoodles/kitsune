use egui::{Align, Layout};
use rust_i18n::t;

use crate::app::KitsuneApp;
use crate::theme::{family_medium, Palette};
use crate::ui::common::empty_state;
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.profiles.is_empty() {
        empty_state(ui, palette, &t!("accounts.empty"));
        add_account_button(app, ui);
        return;
    }

    let any_selected = app.profiles.iter().any(|p| p.selected);

    let profiles = app.profiles.clone();
    for profile in profiles {
        let selected = profile.selected;
        widgets::card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let letter = profile.account.chars().next().unwrap_or('?');
                widgets::avatar(ui, palette, letter, 34.0);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(&profile.account).font(egui::FontId::new(13.5, family_medium())).color(palette.text_primary));
                    ui.label(egui::RichText::new(&profile.tailnet).size(11.5).color(palette.text_secondary));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if selected {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            widgets::status_dot(ui, palette.success, 7.0);
                            ui.label(egui::RichText::new(t!("accounts.active")).size(12.0).color(palette.text_secondary));
                        });
                    } else {
                        let label = if any_selected { t!("accounts.switch") } else { t!("accounts.log_in") };
                        if ui.add_enabled(!app.busy, egui::Button::new(label)).clicked() {
                            app.confirm_switch = Some(profile.clone());
                        }
                        ui.add_space(8.0);
                        if ui.add_enabled(!app.busy, egui::Button::new(t!("accounts.remove"))).clicked() {
                            app.confirm_remove = Some(profile.clone());
                        }
                    }
                });
            });
        });
        ui.add_space(8.0);
    }
    add_account_button(app, ui);
}

fn add_account_button(app: &mut KitsuneApp, ui: &mut egui::Ui) {
    ui.add_space(4.0);
    if ui.add_enabled(!app.busy && app.login.is_none(), egui::Button::new(t!("accounts.add"))).clicked() {
        app.add_account();
    }
}
