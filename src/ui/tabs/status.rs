use egui::{Align, Layout};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::health::{self, Remedy};
use crate::tailscale::{self, Status};
use crate::theme::{family_medium, family_semibold, Palette};
use crate::ui::common::{info_row, warning_alert};
use crate::widgets;

const LINUX_DNS_KB: &str = "https://tailscale.com/kb/1188/linux-dns";
const SUBNETS_KB: &str = "https://tailscale.com/kb/1019/subnets";
const CAPTIVE_PORTAL_PROBE: &str = "http://neverssl.com";
const KEY_EXPIRY_WARNING_DAYS: i64 = 14;
const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1200);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.daemon_unreachable() {
        daemon_card(app, ui, palette);
        return;
    }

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

    if let Some(days) = status.self_.key_expires_in_days(tailscale::unix_now()).filter(|d| *d <= KEY_EXPIRY_WARNING_DAYS) {
        let (title, body) = match days {
            d if d < 0 => (t!("status.key_expired_title"), t!("status.key_expired_body")),
            0 => (t!("status.key_expires_today_title"), t!("status.key_expiry_warning")),
            d => (t!("status.key_expires_soon_title", days = d), t!("status.key_expiry_warning")),
        };
        let enabled = !app.busy && app.login.is_none();
        if warning_alert(ui, palette, &title, &body, &t!("status.reauthenticate"), enabled) {
            app.reauthenticate();
        }
        ui.add_space(14.0);
    }

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        device_name(app, ui, palette, &status);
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
        let key_days = status.self_.key_expires_in_days(tailscale::unix_now());
        if let Some(days) = key_days {
            let value = match days {
                d if d < 0 => t!("status.key_expired"),
                0 => t!("status.key_expires_today"),
                d => t!("status.key_expires_in", days = d),
            };
            info_row(ui, palette, &t!("status.key_expiry"), &value);
        }

        if status.needs_login() {
            ui.add_space(10.0);
            if status.auth_url.is_empty() {
                ui.label(egui::RichText::new(t!("status.waiting_auth_url")).color(palette.text_secondary));
            } else {
                ui.label(egui::RichText::new(t!("status.finish_login")).color(palette.text_secondary));
                ui.hyperlink(&status.auth_url);
                ui.add_space(8.0);
                ui.label(egui::RichText::new(t!("status.scan_qr")).size(12.5).color(palette.text_secondary));
                ui.add_space(6.0);
                widgets::qr_code(ui, &status.auth_url, 4.0);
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
                let custom_server = app.prefs.as_ref().is_some_and(|p| p.uses_custom_control_server());
                if !custom_server && ui.button(t!("status.admin_console")).clicked() {
                    let _ = open::that("https://login.tailscale.com/admin/machines");
                }
            });
        }
    });

    let warnings: Vec<&String> = status.health.iter().filter(|h| health::remedy(h) != Some(Remedy::Hide)).collect();
    if !warnings.is_empty() {
        ui.add_space(14.0);
        widgets::card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(egui::RichText::new(t!("status.health_warnings")).font(egui::FontId::new(14.0, family_medium())).color(palette.warning));
            for warning in warnings {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(format!("• {warning}")).size(13.0).color(palette.text_secondary));
                health_actions(app, ui, &status, warning);
            }
        });
    }
}

fn device_name(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, status: &Status) {
    let Some(mut draft) = app.hostname_draft.take() else {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(status.self_.display_name()).font(egui::FontId::new(18.0, family_semibold())).color(palette.text_primary));
            if !status.self_.id.is_empty() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add_enabled(!app.busy, egui::Button::new(t!("common.rename"))).clicked() {
                        app.hostname_draft = Some(status.self_.host_name.clone());
                    }
                });
            }
        });
        return;
    };
    let name = draft.trim().to_owned();
    let valid = tailscale::is_valid_hostname(&name);
    let mut keep_editing = true;
    ui.horizontal(|ui| {
        let response = ui.add(widgets::input::text(&mut draft, &t!("status.hostname_hint")));
        let submitted = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let save = ui.add_enabled(valid && !app.busy, egui::Button::new(t!("common.save"))).clicked() || submitted;
        if save && valid && !app.busy {
            app.dispatch(Action::SetHostname(name.clone()));
            keep_editing = false;
        }
        if ui.button(t!("common.cancel")).clicked() {
            keep_editing = false;
        }
    });
    if !valid && !name.is_empty() {
        ui.label(egui::RichText::new(t!("status.hostname_invalid")).size(12.0).color(palette.danger));
    }
    if keep_editing {
        app.hostname_draft = Some(draft);
    }
}

fn health_actions(app: &mut KitsuneApp, ui: &mut egui::Ui, status: &Status, warning: &str) {
    let remedy = health::remedy(warning);
    let link = health::link(warning).map(str::to_owned).or_else(|| match remedy {
        Some(Remedy::DnsHelp) => Some(LINUX_DNS_KB.to_owned()),
        Some(Remedy::EnableIpForwarding) => Some(SUBNETS_KB.to_owned()),
        _ => None,
    });
    if remedy.is_none() && link.is_none() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.add_space(12.0);
        let enabled = !app.busy;
        let action = |ui: &mut egui::Ui, label: std::borrow::Cow<'_, str>| ui.add_enabled(enabled, egui::Button::new(label)).clicked();
        match remedy {
            Some(Remedy::Connect) | Some(Remedy::LogIn) => {
                let label = if remedy == Some(Remedy::LogIn) { t!("status.health_log_in") } else { t!("status.health_connect") };
                if action(ui, label) {
                    app.connect();
                }
            }
            Some(Remedy::Update) => {
                if action(ui, t!("status.health_update")) {
                    app.dispatch(Action::UpdateTailscale);
                }
            }
            Some(Remedy::ExitNodeUnavailable) => {
                if action(ui, t!("status.health_exit_node_off")) {
                    app.dispatch(Action::SetExitNode(None));
                }
                if action(ui, t!("status.health_exit_node_auto")) {
                    app.dispatch(Action::SetExitNode(Some(tailscale::AUTO_EXIT_NODE.to_owned())));
                }
            }
            Some(Remedy::AcceptRoutes) => {
                if action(ui, t!("status.accept_routes")) {
                    app.set_bool_pref("accept-routes", true);
                }
            }
            Some(Remedy::DisableStatefulFiltering) => {
                if action(ui, t!("status.health_disable_stateful_filtering")) {
                    app.set_bool_pref("stateful-filtering", false);
                }
            }
            Some(Remedy::EnableSnat) => {
                if action(ui, t!("status.health_enable_snat")) {
                    app.set_bool_pref("snat-subnet-routes", true);
                }
            }
            Some(Remedy::EnableSync) => {
                if action(ui, t!("status.health_enable_sync")) {
                    app.set_bool_pref("sync", true);
                }
            }
            Some(Remedy::EnableIpForwarding) => {
                if action(ui, t!("status.health_enable_ip_forwarding")) {
                    app.dispatch(Action::EnableIpForwarding);
                }
            }
            Some(Remedy::CaptivePortal) => {
                if ui.button(t!("status.health_open_browser")).clicked() {
                    let _ = open::that(CAPTIVE_PORTAL_PROBE);
                }
            }
            Some(Remedy::LockedOut)
                if !status.self_.public_key.is_empty() && ui.button(t!("status.health_copy_sign_command")).clicked() =>
            {
                ui.ctx().copy_text(format!("tailscale lock sign {}", status.self_.public_key));
                app.notify_success(t!("success.copied").into_owned());
            }
            _ => {}
        }
        if let Some(link) = link {
            if ui.button(t!("status.health_learn_more")).clicked() {
                let _ = open::that(link);
            }
        }
    });
}

fn daemon_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("daemon.title")).font(egui::FontId::new(15.0, family_semibold())).color(palette.text_primary));
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t!("daemon.body")).size(12.5).color(palette.text_secondary));
        ui.add_space(10.0);
        if ui.add_enabled(!app.busy, egui::Button::new(t!("daemon.start"))).clicked() {
            app.dispatch(Action::StartDaemon);
        }
    });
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
        ui.add_space(10.0);
        ui.label(egui::RichText::new(t!("operator.terminal_hint")).size(12.0).color(palette.text_muted));
        command_row(app, ui, palette, &format!("sudo tailscale set --operator={user}"));
        if app.operator_grant_failed {
            let login_server = app.prefs.as_ref().and_then(|p| p.login_server_arg()).map(|a| format!(" {a}")).unwrap_or_default();
            ui.label(egui::RichText::new(t!("operator.fallback_hint")).size(12.0).color(palette.text_muted));
            command_row(app, ui, palette, &format!("sudo tailscale up --operator={user}{login_server}"));
        }
    });
}

fn command_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, command: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(command).monospace().size(12.0).color(palette.text_primary));
        if widgets::copy_button(ui, palette, palette.card_bg, false).clicked() {
            ui.ctx().copy_text(command.to_owned());
            app.notify_success(t!("success.copied").into_owned());
        }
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
