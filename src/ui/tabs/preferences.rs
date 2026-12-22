use rust_i18n::t;

use crate::app::{netfilter_mode_label, Action, KitsuneApp};
use crate::health::{self, Remedy};
use crate::tailscale::{self, NetfilterMode, Prefs, RouteError};
use crate::theme::{family_medium, Palette};
use crate::ui::common::{divider, toggle_row};
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some(prefs) = app.prefs.clone() else {
        ui.label(egui::RichText::new(t!("preferences.loading")).color(palette.text_secondary));
        return;
    };

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());

        toggle_row(ui, palette, &t!("preferences.accept_dns_title"), &t!("preferences.accept_dns_subtitle"), None, |ui| {
            let mut v = prefs.accept_dns;
            if widgets::toggle_switch(ui, palette, &mut v).changed() {
                app.set_bool_pref("accept-dns", v);
            }
        });
        divider(ui, palette);

        toggle_row(
            ui, palette, &t!("preferences.accept_routes_title"), &t!("preferences.accept_routes_subtitle"),
            Some(&t!("preferences.accept_routes_help")),
            |ui| {
                let mut v = prefs.accept_routes;
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    app.set_bool_pref("accept-routes", v);
                }
            },
        );
        divider(ui, palette);

        toggle_row(
            ui, palette, &t!("preferences.shields_up_title"), &t!("preferences.shields_up_subtitle"),
            Some(&t!("preferences.shields_up_help")),
            |ui| {
                let mut v = prefs.shields_up;
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    app.set_bool_pref("shields-up", v);
                }
            },
        );
        divider(ui, palette);

        toggle_row(ui, palette, &t!("preferences.ssh_title"), &t!("preferences.ssh_subtitle"), None, |ui| {
            let mut v = prefs.run_ssh;
            if widgets::toggle_switch(ui, palette, &mut v).changed() {
                app.set_bool_pref("ssh", v);
            }
        });
        divider(ui, palette);

        toggle_row(ui, palette, &t!("preferences.webclient_title"), &t!("preferences.webclient_subtitle"), None, |ui| {
            let mut v = prefs.run_webclient;
            if widgets::toggle_switch(ui, palette, &mut v).changed() {
                app.set_bool_pref("webclient", v);
            }
        });
    });

    ui.add_space(14.0);
    advertise_card(app, ui, palette, &prefs);

    ui.add_space(14.0);
    advanced_card(app, ui, palette, &prefs);

    if !prefs.operator_user.is_empty() {
        ui.add_space(10.0);
        ui.label(egui::RichText::new(t!("preferences.operator_user", user = prefs.operator_user)).size(12.0).color(palette.text_muted));
    }
}

fn advertise_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, prefs: &Prefs) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("preferences.advertise_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(10.0);

        toggle_row(
            ui, palette, &t!("preferences.advertise_exit_node_title"), &t!("preferences.advertise_exit_node_subtitle"),
            Some(&t!("preferences.advertise_exit_node_help")),
            |ui| {
                let mut v = prefs.advertise_exit_node;
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    app.set_bool_pref("advertise-exit-node", v);
                }
            },
        );
        divider(ui, palette);

        let mut draft = app.routes_draft.clone().unwrap_or_else(|| prefs.advertise_routes.join(", "));
        let parsed = tailscale::parse_routes(&draft);
        toggle_row(
            ui, palette, &t!("preferences.advertise_routes_title"), &t!("preferences.advertise_routes_subtitle"),
            Some(&t!("preferences.advertise_routes_help")),
            |ui| {
                let can_save = app.routes_draft.is_some() && parsed.is_ok() && !app.busy;
                let save = ui.add_enabled(can_save, egui::Button::new(t!("common.save"))).clicked();
                let field = ui.add(widgets::input::text(&mut draft, &t!("preferences.advertise_routes_hint")));
                let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if field.changed() {
                    app.routes_draft = Some(draft.clone());
                }
                if let (true, Ok(routes)) = (save || (submitted && can_save), &parsed) {
                    app.set_advertise_routes(routes.clone());
                }
            },
        );
        if let Err(error) = &parsed {
            let message = match error {
                RouteError::Invalid(route) => t!("preferences.route_invalid", route = route),
                RouteError::HostBitsSet(route, expected) => t!("preferences.route_host_bits", route = route, expected = expected),
                RouteError::ExitNodeRoute(route) => t!("preferences.route_exit_node", route = route),
            };
            ui.add_space(4.0);
            ui.label(egui::RichText::new(message).size(12.0).color(palette.danger));
        }

        let advertising = prefs.advertise_exit_node || !prefs.advertise_routes.is_empty();
        if advertising && !prefs.uses_custom_control_server() {
            ui.add_space(10.0);
            ui.label(egui::RichText::new(t!("preferences.advertise_approval_hint")).size(12.0).color(palette.text_muted));
            ui.add_space(4.0);
            if ui.button(t!("status.admin_console")).clicked() {
                let _ = open::that("https://login.tailscale.com/admin/machines");
            }
        }

        let ip_forwarding_off = app
            .status
            .as_ref()
            .is_some_and(|s| s.health.iter().any(|h| health::remedy(h) == Some(Remedy::EnableIpForwarding)));
        if ip_forwarding_off {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                widgets::status_dot(ui, palette.warning, 8.0);
                ui.label(egui::RichText::new(t!("preferences.ip_forwarding_off")).size(12.5).color(palette.warning));
            });
            ui.add_space(4.0);
            if ui.add_enabled(!app.busy, egui::Button::new(t!("status.health_enable_ip_forwarding"))).clicked() {
                app.dispatch(Action::EnableIpForwarding);
            }
        }
    });
}

fn advanced_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, prefs: &Prefs) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let title = egui::RichText::new(t!("preferences.advanced_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary);
        egui::CollapsingHeader::new(title).id_salt("preferences-advanced").show_unindented(ui, |ui| {
            ui.add_space(10.0);

            toggle_row(
                ui, palette, &t!("preferences.stateful_filtering_title"), &t!("preferences.stateful_filtering_subtitle"),
                Some(&t!("preferences.stateful_filtering_help")),
                |ui| {
                    let mut v = prefs.stateful_filtering;
                    if widgets::toggle_switch(ui, palette, &mut v).changed() {
                        app.set_bool_pref("stateful-filtering", v);
                    }
                },
            );
            divider(ui, palette);

            toggle_row(
                ui, palette, &t!("preferences.netfilter_title"), &t!("preferences.netfilter_subtitle"),
                Some(&t!("preferences.netfilter_help")),
                |ui| {
                    let current = prefs.netfilter_mode;
                    egui::ComboBox::from_id_salt("netfilter-mode")
                        .selected_text(netfilter_mode_label(current.flag_value()))
                        .show_ui(ui, |ui| {
                            for mode in NetfilterMode::ALL {
                                let clicked = ui.selectable_label(mode == current, netfilter_mode_label(mode.flag_value())).clicked();
                                if clicked && mode != current && !app.busy {
                                    app.set_netfilter_mode(mode);
                                }
                            }
                        });
                },
            );
            divider(ui, palette);

            toggle_row(
                ui, palette, &t!("preferences.report_posture_title"), &t!("preferences.report_posture_subtitle"),
                Some(&t!("preferences.report_posture_help")),
                |ui| {
                    let mut v = prefs.report_posture;
                    if widgets::toggle_switch(ui, palette, &mut v).changed() {
                        app.set_bool_pref("report-posture", v);
                    }
                },
            );
            divider(ui, palette);

            toggle_row(ui, palette, &t!("preferences.auto_update_title"), &t!("preferences.auto_update_subtitle"), None, |ui| {
                let mut v = prefs.auto_update;
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    app.set_bool_pref("auto-update", v);
                }
            });
            divider(ui, palette);

            let mut draft = app.relay_port_draft.clone().unwrap_or_else(|| prefs.relay_server_port.clone());
            let port = draft.trim().to_owned();
            let valid = tailscale::is_valid_relay_port(&port);
            toggle_row(
                ui, palette, &t!("preferences.relay_server_title"), &t!("preferences.relay_server_subtitle"),
                Some(&t!("preferences.relay_server_help")),
                |ui| {
                    let can_save = app.relay_port_draft.is_some() && valid && !app.busy;
                    let save = ui.add_enabled(can_save, egui::Button::new(t!("common.save"))).clicked();
                    let field = ui.add(widgets::input::text(&mut draft, &t!("preferences.relay_server_hint")).desired_width(120.0));
                    let submitted = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if field.changed() {
                        app.relay_port_draft = Some(draft.clone());
                    }
                    if save || (submitted && can_save) {
                        app.set_relay_server_port(port.clone());
                    }
                },
            );
            if !valid {
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t!("preferences.relay_server_invalid")).size(12.0).color(palette.danger));
            }
        });
    });
}
