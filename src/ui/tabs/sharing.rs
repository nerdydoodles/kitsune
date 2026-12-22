use egui::{Align, Layout};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::tailscale::{self, DriveShare, ServeEntry, ServeProtocol};
use crate::theme::{family_medium, Palette};
use crate::ui::common::divider;
use crate::widgets;

const TAILDRIVE_HELP_URL: &str = "https://tailscale.com/kb/1369/taildrive";
const FUNNEL_HELP_URL: &str = "https://tailscale.com/kb/1223/funnel";
const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1500);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    serve_card(app, ui, palette);
    ui.add_space(14.0);
    drive_card(app, ui, palette);
}

fn serve_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("sharing.serve_title"));
        ui.label(egui::RichText::new(t!("sharing.serve_body")).size(12.5).color(palette.text_secondary));
        ui.add_space(10.0);

        match app.serve.clone() {
            None => muted(ui, palette, &t!("sharing.loading")),
            Some(Err(e)) => error_text(ui, palette, &e),
            Some(Ok(entries)) if entries.is_empty() => muted(ui, palette, &t!("sharing.serve_empty")),
            Some(Ok(entries)) => {
                for (i, entry) in entries.iter().enumerate() {
                    if i > 0 {
                        divider(ui, palette);
                    }
                    serve_row(app, ui, palette, entry);
                }
            }
        }

        divider(ui, palette);
        section_label(ui, palette, &t!("sharing.share_port_title"));
        share_port_form(app, ui, palette);
        ui.add_space(10.0);
        let loading = app.serve_loading;
        refresh_button(app, ui, loading);
    });
}

fn serve_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, entry: &ServeEntry) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(&entry.url).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
            ui.label(egui::RichText::new(format!("→ {}", entry.target)).size(11.5).color(palette.text_secondary));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (color, label) = if entry.funnel {
                    (palette.warning, t!("sharing.public"))
                } else {
                    (palette.success, t!("sharing.tailnet_only"))
                };
                widgets::status_dot(ui, color, 7.0);
                ui.label(egui::RichText::new(label).size(11.5).color(palette.text_secondary));
            });
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if entry.foreground {
                muted(ui, palette, &t!("sharing.foreground"));
            } else if ui.add_enabled(!app.busy, egui::Button::new(t!("sharing.stop"))).clicked() {
                app.confirm_stop_serve = Some(entry.clone());
            }
            if entry.is_web() && ui.button(t!("sharing.open")).clicked() {
                let _ = open::that(&entry.url);
            }
            ui.add_space(4.0);
            let just_copied =
                app.copied_ip.as_ref().is_some_and(|(copied, at)| *copied == entry.url && at.elapsed() < COPIED_FEEDBACK);
            if widgets::copy_button(ui, palette, palette.card_bg, just_copied).on_hover_text(t!("sharing.copy_url")).clicked() {
                ui.ctx().copy_text(entry.url.clone());
                app.copied_ip = Some((entry.url.clone(), std::time::Instant::now()));
            }
        });
    });
}

fn share_port_form(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.horizontal(|ui| {
        for protocol in ServeProtocol::ALL {
            ui.radio_value(&mut app.serve_protocol, protocol, protocol.label());
            ui.add_space(6.0);
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.add(widgets::input::text(&mut app.serve_local_port, &t!("sharing.local_port_hint")).desired_width(130.0));
        let serve_port_hint = match app.serve_protocol.default_serve_port() {
            Some(port) => t!("sharing.serve_port_hint", port = port),
            None => t!("sharing.serve_port_same_hint"),
        };
        ui.add(widgets::input::text(&mut app.serve_port, &serve_port_hint).desired_width(150.0));
    });
    ui.add_space(6.0);

    let funnel_supported = app.serve_protocol.supports_funnel();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.0;
        ui.add_enabled_ui(funnel_supported, |ui| {
            let mut funnel = app.serve_funnel && funnel_supported;
            if ui.checkbox(&mut funnel, t!("sharing.public_funnel")).changed() {
                app.serve_funnel = funnel;
            }
        });
        widgets::help_icon(ui, palette, &t!("sharing.funnel_help"));
        if ui.link(t!("sharing.learn_more")).clicked() {
            let _ = open::that(FUNNEL_HELP_URL);
        }
    });
    if !funnel_supported {
        muted(ui, palette, &t!("sharing.funnel_http_unsupported"));
    }

    let request = app.serve_request();
    let has_input = !app.serve_local_port.trim().is_empty() || !app.serve_port.trim().is_empty();
    if request.is_none() && has_input {
        ui.label(egui::RichText::new(t!("sharing.port_invalid")).size(12.0).color(palette.danger));
    }
    ui.add_space(6.0);
    if ui.add_enabled(!app.busy && request.is_some(), egui::Button::new(t!("sharing.share_port"))).clicked() {
        if let Some(request) = request {
            app.dispatch(Action::Serve(request));
        }
    }
}

fn drive_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("sharing.drive_title"));
        ui.label(egui::RichText::new(t!("sharing.drive_body")).size(12.5).color(palette.text_secondary));
        ui.add_space(10.0);

        match app.drive.clone() {
            None => muted(ui, palette, &t!("sharing.loading")),
            Some(Err(e)) if tailscale::is_drive_not_enabled(&e) => {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    widgets::status_dot(ui, palette.warning, 7.0);
                    ui.label(egui::RichText::new(t!("sharing.drive_not_enabled_title")).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
                });
                ui.add_space(4.0);
                ui.label(egui::RichText::new(t!("sharing.drive_not_enabled_body")).size(12.5).color(palette.text_secondary));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(t!("sharing.drive_learn_more")).clicked() {
                        let _ = open::that(TAILDRIVE_HELP_URL);
                    }
                    let loading = app.drive_loading;
                    refresh_button(app, ui, loading);
                });
                return;
            }
            Some(Err(e)) => error_text(ui, palette, &e),
            Some(Ok(shares)) if shares.is_empty() => muted(ui, palette, &t!("sharing.drive_empty")),
            Some(Ok(shares)) => {
                for (i, share) in shares.iter().enumerate() {
                    if i > 0 {
                        divider(ui, palette);
                    }
                    drive_row(app, ui, palette, share);
                }
            }
        }

        divider(ui, palette);
        section_label(ui, palette, &t!("sharing.share_folder_title"));
        share_folder_form(app, ui, palette);
        ui.add_space(10.0);
        let loading = app.drive_loading;
        refresh_button(app, ui, loading);
    });
}

fn drive_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, share: &DriveShare) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(&share.name).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
            ui.label(egui::RichText::new(&share.path).size(11.5).color(palette.text_secondary));
        });
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui.add_enabled(!app.busy, egui::Button::new(t!("sharing.unshare"))).clicked() {
                app.confirm_unshare = Some(share.clone());
            }
        });
    });
}

fn share_folder_form(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.horizontal(|ui| {
        ui.add(widgets::input::text(&mut app.drive_name, &t!("sharing.share_name_hint")).desired_width(160.0));
        ui.add(widgets::input::text(&mut app.drive_path, &t!("sharing.folder_hint")).desired_width(240.0));
        if !app.picker_unavailable && ui.add_enabled(!app.picking, egui::Button::new(t!("sharing.choose_folder"))).clicked() {
            app.pick_drive_folder();
        }
    });
    let name_invalid = !app.drive_name.trim().is_empty() && tailscale::normalize_share_name(&app.drive_name).is_none();
    let path_invalid = !app.drive_path.trim().is_empty() && !app.drive_path.trim().starts_with('/');
    if name_invalid {
        ui.label(egui::RichText::new(t!("sharing.share_name_invalid")).size(12.0).color(palette.danger));
    } else if path_invalid {
        ui.label(egui::RichText::new(t!("sharing.folder_invalid")).size(12.0).color(palette.danger));
    }
    ui.add_space(6.0);
    let request = app.drive_share_request();
    if ui.add_enabled(!app.busy && request.is_some(), egui::Button::new(t!("sharing.share_folder"))).clicked() {
        if let Some((name, path)) = request {
            app.dispatch(Action::DriveShare(name, path));
        }
    }
}

fn refresh_button(app: &mut KitsuneApp, ui: &mut egui::Ui, loading: bool) {
    if loading {
        ui.spinner();
    } else if ui.button(t!("sharing.refresh")).clicked() {
        app.refresh_sharing();
    }
}

fn card_title(ui: &mut egui::Ui, palette: &Palette, title: &str) {
    ui.label(egui::RichText::new(title).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
}

fn section_label(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).font(egui::FontId::new(12.0, family_medium())).color(palette.text_muted));
    ui.add_space(6.0);
}

fn muted(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).size(12.5).color(palette.text_muted));
}

fn error_text(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).size(12.5).color(palette.danger));
}
