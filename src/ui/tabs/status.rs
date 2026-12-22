use egui::{Align, Layout};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::tailscale;
use crate::theme::{family_medium, family_semibold, Palette};
use crate::ui::common::info_row;
use crate::widgets;

const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1200);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some(status) = app.status.clone() else {
        match &app.status_error {
            Some(error) => ui.label(egui::RichText::new(t!("status.couldnt_read_status", error = error)).color(palette.danger)),
            None => ui.label(egui::RichText::new(t!("common.loading_status")).color(palette.text_secondary)),
        };
        return;
    };

    if let Some(user) = app.operator_prompt_user() {
        operator_card(app, ui, palette, &user);
        ui.add_space(14.0);
    }

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(status.self_.display_name()).font(egui::FontId::new(18.0, family_semibold())).color(palette.text_primary));
        ui.add_space(6.0);

        info_row(ui, palette, &t!("status.state"), &status.state_label());
        if let Some(tailnet) = &status.current_tailnet {
            info_row(ui, palette, &t!("status.tailnet"), &tailnet.name);
        }
        if !status.tailscale_ips.is_empty() {
            ip_rows(app, ui, palette, &status.tailscale_ips);
        }
        if let Some(exit) = status.active_exit_node() {
            info_row(ui, palette, &t!("status.exit_node"), exit.display_name());
        }

        if status.needs_login() {
            ui.add_space(10.0);
            if status.auth_url.is_empty() {
                ui.label(egui::RichText::new(t!("status.waiting_auth_url")).color(palette.text_secondary));
            } else {
                ui.label(egui::RichText::new(t!("status.finish_login")).color(palette.text_secondary));
                ui.hyperlink(&status.auth_url);
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if !status.auth_url.is_empty() && ui.button(t!("status.open_in_browser")).clicked() {
                    let _ = open::that(&status.auth_url);
                }
                if app.login.is_some() && ui.button(t!("status.cancel_login")).clicked() {
                    app.cancel_login();
                }
            });
        }

        if !status.self_.id.is_empty() {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add_enabled(!app.busy, egui::Button::new(t!("status.log_out"))).clicked() {
                    app.dispatch(Action::Logout);
                }
                if ui.button(t!("status.admin_console")).clicked() {
                    let _ = open::that("https://login.tailscale.com/admin/machines");
                }
            });
        }
    });

    if !status.health.is_empty() {
        ui.add_space(14.0);
        widgets::card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(t!("status.health_warnings")).font(egui::FontId::new(14.0, family_medium())).color(palette.warning));
            for h in &status.health {
                let warning = egui::RichText::new(format!("• {h}")).size(13.0).color(palette.text_secondary);
                if !tailscale::is_accept_routes_warning(h) {
                    ui.label(warning);
                    continue;
                }
                ui.horizontal(|ui| {
                    let button_height =
                        ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
                    ui.set_min_height(button_height);
                    ui.label(warning);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.add_enabled(!app.busy, egui::Button::new(t!("status.accept_routes"))).clicked() {
                            app.set_bool_pref("accept-routes", true);
                        }
                    });
                });
            }
        });
    }
}

fn operator_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, user: &str) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("operator.title")).font(egui::FontId::new(15.0, family_semibold())).color(palette.text_primary));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t!("operator.body", user = user)).size(12.5).color(palette.text_secondary));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t!("operator.per_account")).size(12.5).color(palette.text_secondary));
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui.add_enabled(!app.busy, egui::Button::new(t!("operator.allow"))).clicked() {
                app.dispatch(Action::GrantOperatorPermission);
            }
            if ui.button(t!("operator.not_now")).clicked() {
                app.dismiss_operator_prompt();
            }
        });
    });
}

fn ip_rows(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, ips: &[String]) {
    for (i, ip) in ips.iter().enumerate() {
        ui.horizontal(|ui| {
            if i == 0 {
                ui.label(egui::RichText::new(t!("status.ips")).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let just_copied = app
                    .copied_ip
                    .as_ref()
                    .is_some_and(|(copied, at)| copied == ip && at.elapsed() < COPIED_FEEDBACK);
                if widgets::copy_button(ui, palette, palette.card_bg, just_copied).clicked() {
                    ui.ctx().copy_text(ip.clone());
                    app.copied_ip = Some((ip.clone(), std::time::Instant::now()));
                }
                ui.add_space(6.0);
                ui.label(egui::RichText::new(ip).size(12.5).color(palette.text_primary));
            });
        });
        ui.add_space(2.0);
    }
}
