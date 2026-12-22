use egui::{Align, Layout};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::tailscale;
use crate::theme::{family_medium, Palette};
use crate::ui::common::empty_state;
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.profiles.is_empty() {
        empty_state(ui, palette, &t!("accounts.empty"));
        add_account_button(app, ui, palette);
        return;
    }

    let any_selected = app.profiles.iter().any(|p| p.selected);

    let profiles = app.profiles.clone();
    for profile in profiles {
        let selected = profile.selected;
        widgets::card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let letter = profile.display_name().chars().next().unwrap_or('?');
                widgets::avatar(ui, palette, letter, 34.0);
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    if selected && app.nickname_draft.is_some() {
                        nickname_editor(app, ui);
                    } else {
                        ui.label(egui::RichText::new(profile.display_name()).font(egui::FontId::new(13.5, family_medium())).color(palette.text_primary));
                    }
                    let mut details = Vec::new();
                    if profile.has_nickname() {
                        details.push(profile.account.as_str());
                    }
                    details.push(profile.tailnet.as_str());
                    if let Some(host) = app.prefs.as_ref().filter(|_| selected).and_then(|p| p.custom_control_server_host()) {
                        details.push(host);
                    }
                    ui.label(egui::RichText::new(details.join(" · ")).size(11.5).color(palette.text_secondary));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if selected {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            widgets::status_dot(ui, palette.success, 7.0);
                            ui.label(egui::RichText::new(t!("accounts.active")).size(12.0).color(palette.text_secondary));
                        });
                        if app.nickname_draft.is_none() {
                            ui.add_space(8.0);
                            if ui.add_enabled(!app.busy, egui::Button::new(t!("common.rename"))).clicked() {
                                app.nickname_draft = Some(profile.display_name().to_owned());
                            }
                        }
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
    add_account_button(app, ui, palette);
}

fn add_account_button(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.add_space(4.0);
    let server_valid = app.custom_server_input().is_none_or(tailscale::is_valid_control_url);
    ui.horizontal(|ui| {
        let enabled = !app.busy && app.login.is_none() && server_valid;
        if ui.add_enabled(enabled, egui::Button::new(t!("accounts.add"))).clicked() {
            app.add_account();
        }
        ui.add_space(8.0);
        ui.checkbox(&mut app.use_custom_server, t!("accounts.use_custom_server"));
    });
    if app.use_custom_server {
        ui.add_space(6.0);
        ui.add(widgets::input::text(&mut app.custom_server, &t!("accounts.custom_server_hint")).desired_width(320.0));
        let hint = if server_valid || app.custom_server.trim().is_empty() {
            egui::RichText::new(t!("accounts.custom_server_help")).color(palette.text_muted)
        } else {
            egui::RichText::new(t!("accounts.custom_server_invalid")).color(palette.danger)
        };
        ui.label(hint.size(12.0));
    }
}

fn nickname_editor(app: &mut KitsuneApp, ui: &mut egui::Ui) {
    let Some(mut draft) = app.nickname_draft.take() else { return };
    let mut keep_editing = true;
    ui.horizontal(|ui| {
        let response = ui.add(widgets::input::text(&mut draft, &t!("accounts.nickname_hint")));
        let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let save = ui.add_enabled(!app.busy, egui::Button::new(t!("common.save"))).clicked() || submitted;
        if save && !app.busy {
            app.dispatch(Action::SetNickname(draft.trim().to_owned()));
            keep_editing = false;
        }
        if ui.button(t!("common.cancel")).clicked() {
            keep_editing = false;
        }
    });
    if keep_editing {
        app.nickname_draft = Some(draft);
    }
}
