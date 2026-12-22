use std::path::PathBuf;

use egui::Color32;
use rust_i18n::t;

use crate::app::{Action, KitsuneApp, SUPPORTED_LOCALES};
use crate::network::{ExitChoice, Network};
use crate::notify::{self, Category};
use crate::theme::{family_medium, family_phosphor, Palette};
use crate::ui::common::{divider, info_row, toggle_row};
use crate::widgets;
use crate::widgets::icon::Icon;

const SPONSOR_PINK: Color32 = Color32::from_rgb(0xEA, 0x4A, 0xAA);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    if app.official_tray_running && !app.official_tray_notice_dismissed {
        official_tray_card(app, ui, palette);
        ui.add_space(14.0);
    }

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());

        toggle_row(
            ui, palette, &t!("settings.start_at_login_title"), &t!("settings.start_at_login_subtitle"), None,
            |ui| {
                let mut v = app.start_on_boot;
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    app.set_start_on_boot(v);
                }
            },
        );

        divider(ui, palette);

        let tray_help = if app.tray_available { None } else { Some(t!("settings.minimize_to_tray_help")) };
        toggle_row(
            ui, palette, &t!("settings.minimize_to_tray_title"), &t!("settings.minimize_to_tray_subtitle"), tray_help.as_deref(),
            |ui| {
                ui.add_enabled_ui(app.tray_available, |ui| {
                    let mut v = app.minimize_to_tray_on_close;
                    if widgets::toggle_switch(ui, palette, &mut v).changed() {
                        app.set_minimize_to_tray(v);
                    }
                });
            },
        );

        divider(ui, palette);

        toggle_row(ui, palette, &t!("settings.confirm_disconnect_title"), &t!("settings.confirm_disconnect_subtitle"), None, |ui| {
            widgets::toggle_switch(ui, palette, &mut app.confirm_disconnect);
        });

        divider(ui, palette);

        toggle_row(ui, palette, &t!("settings.disconnect_on_quit_title"), &t!("settings.disconnect_on_quit_subtitle"), None, |ui| {
            widgets::toggle_switch(ui, palette, &mut app.disconnect_on_quit);
        });

        divider(ui, palette);

        toggle_row(ui, palette, &t!("settings.language"), &t!("settings.language_subtitle"), None, |ui| {
            language_combo(ui);
        });
    });

    ui.add_space(14.0);
    network_rules_card(app, ui, palette);

    ui.add_space(14.0);
    notifications_card(ui, palette);

    ui.add_space(14.0);
    taildrop_card(app, ui, palette);

    ui.add_space(14.0);
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("settings.about")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(6.0);
        info_row(ui, palette, "Kitsune", &format!("v{}", env!("CARGO_PKG_VERSION")));
        if let Some(status) = &app.status {
            info_row(ui, palette, "Tailscale", &status.version);
        }
        if let Some(latest) = app.status.as_ref().and_then(|s| s.available_update()).map(str::to_owned) {
            ui.add_space(6.0);
            toggle_row(
                ui, palette, &t!("settings.update_available", version = latest), &t!("settings.update_available_subtitle"), None,
                |ui| {
                    if ui.add_enabled(!app.busy, egui::Button::new(t!("settings.update"))).clicked() {
                        app.dispatch(Action::UpdateTailscale);
                    }
                },
            );
        }
        ui.add_space(8.0);
        if sponsor_button(ui, palette).clicked() {
            let _ = open::that("https://github.com/sponsors/cesardonascimento");
        }
    });
}

fn notifications_card(ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(
            egui::RichText::new(t!("settings.notifications"))
                .font(egui::FontId::new(14.0, family_medium()))
                .color(palette.text_primary),
        );
        ui.add_space(10.0);
        for (i, category) in Category::ALL.into_iter().enumerate() {
            if i > 0 {
                divider(ui, palette);
            }
            let (title, subtitle) = match category {
                Category::Connection => (t!("settings.notify_connection_title"), t!("settings.notify_connection_subtitle")),
                Category::ExitNodeLost => (t!("settings.notify_exit_node_title"), t!("settings.notify_exit_node_subtitle")),
                Category::KeyExpiring => (t!("settings.notify_key_expiry_title"), t!("settings.notify_key_expiry_subtitle")),
                Category::HealthWarning => (t!("settings.notify_health_title"), t!("settings.notify_health_subtitle")),
                Category::PeerOnline => (t!("settings.notify_peers_title"), t!("settings.notify_peers_subtitle")),
                Category::FileReceived => (t!("settings.notify_files_title"), t!("settings.notify_files_subtitle")),
                Category::NetworkRule => (t!("settings.notify_network_rule_title"), t!("settings.notify_network_rule_subtitle")),
            };
            toggle_row(ui, palette, &title, &subtitle, None, |ui| {
                let mut v = notify::is_enabled(category);
                if widgets::toggle_switch(ui, palette, &mut v).changed() {
                    notify::set_enabled(category, v);
                }
            });
        }
    });
}

fn card_title(ui: &mut egui::Ui, palette: &Palette, title: &str) {
    ui.label(egui::RichText::new(title).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
}

fn section_label(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).font(egui::FontId::new(12.0, family_medium())).color(palette.text_muted));
    ui.add_space(6.0);
}

fn official_tray_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            widgets::status_dot(ui, palette.warning, 8.0);
            card_title(ui, palette, &t!("official_tray.title"));
        });
        ui.add_space(6.0);
        ui.label(egui::RichText::new(t!("official_tray.body")).size(12.5).color(palette.text_secondary));
        ui.add_space(8.0);
        for (text, command) in [
            (t!("official_tray.systemd"), "systemctl --user disable --now tailscale-systray"),
            (t!("official_tray.autostart"), "rm ~/.config/autostart/tailscale-systray.desktop"),
        ] {
            ui.label(egui::RichText::new(text).size(12.5).color(palette.text_secondary));
            ui.label(egui::RichText::new(command).monospace().size(12.0).color(palette.text_primary));
            ui.add_space(6.0);
        }
        ui.add_space(4.0);
        if ui.button(t!("official_tray.dismiss")).clicked() {
            app.dismiss_official_tray_notice();
        }
    });
}

fn network_rules_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("network_rules.title"));
        ui.add_space(10.0);

        let unavailable_help = app.network_unavailable.then(|| t!("network_rules.unavailable_help"));
        toggle_row(
            ui, palette, &t!("network_rules.enable_title"), &t!("network_rules.enable_subtitle"), unavailable_help.as_deref(),
            |ui| {
                ui.add_enabled_ui(!app.network_unavailable, |ui| {
                    let mut v = app.network_rules.enabled && !app.network_unavailable;
                    if widgets::toggle_switch(ui, palette, &mut v).changed() {
                        app.set_network_rules_enabled(v);
                    }
                });
            },
        );
        if app.network_unavailable {
            return;
        }

        divider(ui, palette);

        let current = app.network.clone();
        let current_label = match &current {
            None => t!("network_rules.checking").into_owned(),
            Some(Network::Offline) => t!("network_rules.offline").into_owned(),
            Some(Network::Wired) => t!("network_rules.wired").into_owned(),
            Some(network @ Network::Wifi(ssid)) if app.network_rules.is_trusted(network) => {
                t!("network_rules.wifi_trusted", name = ssid).into_owned()
            }
            Some(Network::Wifi(ssid)) => t!("network_rules.wifi_untrusted", name = ssid).into_owned(),
        };
        toggle_row(ui, palette, &t!("network_rules.current_title"), &current_label, None, |ui| {
            if let Some(network @ Network::Wifi(ssid)) = &current {
                if !app.network_rules.is_trusted(network) && ui.button(t!("network_rules.trust_current")).clicked() {
                    app.network_rules.trust(ssid);
                }
            }
        });

        divider(ui, palette);

        section_label(ui, palette, &t!("network_rules.trusted_title"));
        if app.network_rules.trusted.is_empty() {
            ui.label(egui::RichText::new(t!("network_rules.no_trusted")).size(12.5).color(palette.text_secondary));
        }
        let mut remove = None;
        for (i, ssid) in app.network_rules.trusted.iter().enumerate() {
            let button_height = ui.text_style_height(&egui::TextStyle::Button) + 2.0 * ui.spacing().button_padding.y;
            let row = egui::vec2(ui.available_width(), button_height.max(ui.spacing().interact_size.y));
            ui.allocate_ui_with_layout(row, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(ssid).size(13.0).color(palette.text_primary));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(t!("network_rules.remove")).clicked() {
                        remove = Some(i);
                    }
                });
            });
        }
        if let Some(i) = remove {
            app.network_rules.trusted.remove(i);
        }

        divider(ui, palette);

        section_label(ui, palette, &t!("network_rules.untrusted_section"));
        toggle_row(ui, palette, &t!("network_rules.connect_title"), &t!("network_rules.connect_subtitle"), None, |ui| {
            widgets::toggle_switch(ui, palette, &mut app.network_rules.connect_untrusted);
        });
        ui.add_space(8.0);
        toggle_row(ui, palette, &t!("network_rules.exit_node_title"), &t!("network_rules.exit_node_subtitle"), None, |ui| {
            exit_node_combo(app, ui);
        });

        divider(ui, palette);

        section_label(ui, palette, &t!("network_rules.trusted_section"));
        toggle_row(
            ui, palette, &t!("network_rules.disconnect_title"), &t!("network_rules.disconnect_subtitle"), None,
            |ui| {
                widgets::toggle_switch(ui, palette, &mut app.network_rules.disconnect_trusted);
            },
        );
    });
}

fn exit_node_combo(app: &mut KitsuneApp, ui: &mut egui::Ui) {
    let candidates: Vec<String> = app
        .status
        .as_ref()
        .map(|s| s.exit_node_candidates().iter().map(|p| p.display_name().to_owned()).collect())
        .unwrap_or_default();
    let label = |choice: &ExitChoice| match choice {
        ExitChoice::Off => t!("exit_node.none_title").into_owned(),
        ExitChoice::Auto => t!("exit_node.auto_title").into_owned(),
        ExitChoice::Node(name) => name.clone(),
    };
    let selected = &mut app.network_rules.untrusted_exit;
    egui::ComboBox::from_id_salt("network-rules-exit-node").selected_text(label(selected)).show_ui(ui, |ui| {
        let options = [ExitChoice::Off, ExitChoice::Auto]
            .into_iter()
            .chain(candidates.into_iter().map(ExitChoice::Node));
        for option in options {
            let text = label(&option);
            ui.selectable_value(selected, option, text);
        }
    });
}

fn taildrop_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("settings.taildrop")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(10.0);

        toggle_row(ui, palette, &t!("settings.receive_files_title"), &t!("settings.receive_files_subtitle"), None, |ui| {
            widgets::toggle_switch(ui, palette, &mut app.receive_files);
        });

        divider(ui, palette);

        let folder = app.receive_folder.display().to_string();
        toggle_row(ui, palette, &t!("settings.receive_folder_title"), &folder, None, |ui| {
            if ui.button(t!("settings.open_folder")).clicked() {
                let _ = open::that(&app.receive_folder);
            }
            if app.picker_unavailable {
                let field = ui.add(widgets::input::text(&mut app.receive_folder_draft, &t!("settings.receive_folder_hint")));
                if field.lost_focus() && !app.receive_folder_draft.trim().is_empty() {
                    let folder = PathBuf::from(app.receive_folder_draft.trim());
                    app.set_receive_folder(folder);
                }
            } else if ui.add_enabled(!app.picking, egui::Button::new(t!("settings.change_folder"))).clicked() {
                app.pick_receive_folder();
            }
        });
    });
}

fn language_combo(ui: &mut egui::Ui) {
    let current = rust_i18n::locale().to_string();
    let current_label = SUPPORTED_LOCALES
        .iter()
        .find(|(code, _)| *code == current)
        .map(|(_, name)| *name)
        .unwrap_or(current.as_str());

    egui::ComboBox::from_id_salt("language-select").selected_text(current_label).show_ui(ui, |ui| {
        for (code, name) in SUPPORTED_LOCALES {
            if ui.selectable_label(current == code, name).clicked() {
                rust_i18n::set_locale(code);
            }
        }
    });
}

fn sponsor_button(ui: &mut egui::Ui, palette: &Palette) -> egui::Response {
    let mut job = egui::text::LayoutJob::default();
    job.append(
        Icon::Heart.glyph(),
        0.0,
        egui::TextFormat {
            font_id: egui::FontId::new(14.0, family_phosphor()),
            color: SPONSOR_PINK,
            valign: egui::Align::Center,
            ..Default::default()
        },
    );
    job.append(
        &t!("settings.sponsor"),
        6.0,
        egui::TextFormat {
            font_id: egui::FontId::new(13.5, family_medium()),
            color: palette.text_primary,
            valign: egui::Align::Center,
            ..Default::default()
        },
    );
    ui.add(egui::Button::new(job))
}
