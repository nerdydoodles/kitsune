use std::path::PathBuf;

use egui::Color32;
use rust_i18n::t;

use crate::app::{KitsuneApp, SUPPORTED_LOCALES};
use crate::notify::{self, Category};
use crate::theme::{family_medium, family_phosphor, Palette};
use crate::ui::common::{divider, info_row, toggle_row};
use crate::widgets;
use crate::widgets::icon::Icon;

const SPONSOR_PINK: Color32 = Color32::from_rgb(0xEA, 0x4A, 0xAA);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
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

        toggle_row(ui, palette, &t!("settings.language"), &t!("settings.language_subtitle"), None, |ui| {
            language_combo(ui);
        });
    });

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
