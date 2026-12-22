use rust_i18n::t;

use crate::app::KitsuneApp;
use crate::tailscale::{self, Availability, PolicySetting, Service};
use crate::theme::{family_medium, Palette};
use crate::ui::common::{card_title, divider, info_row, marker_row, section_label};
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    ui.horizontal(|ui| {
        if app.tailnet_loading() {
            ui.spinner();
        } else if ui.button(t!("tailnet.refresh")).clicked() {
            app.refresh_tailnet();
        }
    });
    ui.add_space(12.0);

    lock_card(app, ui, palette);
    ui.add_space(14.0);
    services_card(app, ui, palette);
    ui.add_space(14.0);
    policies_card(app, ui, palette);
}

fn lock_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let mut copied = false;
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tailnet.lock_title"));
        ui.add_space(8.0);
        let Some(lock) = available(ui, palette, app.lock_status.as_ref(), &t!("tailnet.unsupported")) else { return };

        let (color, text) =
            if lock.enabled { (palette.success, t!("tailnet.enabled")) } else { (palette.text_muted, t!("tailnet.disabled")) };
        marker_row(ui, palette, &t!("tailnet.lock_state"), color, &text);
        if lock.knows_signing_state() {
            let (color, text) = if lock.is_locked_out() {
                (palette.danger, t!("tailnet.lock_locked_out"))
            } else {
                (palette.success, t!("tailnet.lock_signed"))
            };
            marker_row(ui, palette, &t!("tailnet.lock_this_device"), color, &text);
        }
        if !lock.public_key.is_empty() {
            info_row(ui, palette, &t!("tailnet.lock_key"), &tailscale::abbreviate_key(&lock.public_key));
        }

        if lock.is_locked_out() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(t!("tailnet.lock_sign_hint")).size(12.5).color(palette.text_secondary));
            ui.add_space(4.0);
            if ui.button(t!("tailnet.lock_copy_sign_command")).clicked() {
                ui.ctx().copy_text(lock.sign_command());
                copied = true;
            }
        }

        if lock.enabled && !lock.trusted_keys.is_empty() {
            divider(ui, palette);
            section_label(ui, palette, &t!("tailnet.lock_trusted_keys"));
            for key in &lock.trusted_keys {
                let mut value = if key.votes == 1 {
                    t!("tailnet.lock_vote").into_owned()
                } else {
                    t!("tailnet.lock_votes", count = key.votes).into_owned()
                };
                if key.public == lock.public_key {
                    value = format!("{}  ·  {value}", t!("tailnet.lock_this_device"));
                } else if key.is_pre_auth_key() {
                    value = format!("{}  ·  {value}", t!("tailnet.lock_pre_auth_key"));
                }
                info_row(ui, palette, &tailscale::abbreviate_key(&key.public), &value);
            }
        }
    });
    if copied {
        app.notify_success(t!("success.copied").into_owned());
    }
}

fn services_card(app: &KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tailnet.services_title"));
        ui.add_space(2.0);
        muted(ui, palette, &t!("tailnet.services_subtitle"));
        ui.add_space(8.0);
        let unsupported = t!("tailnet.requires_version", version = tailscale::SERVICES_MIN_VERSION);
        let Some(services) = available(ui, palette, app.services.as_ref(), &unsupported) else { return };
        if services.is_empty() {
            muted(ui, palette, &t!("tailnet.services_empty"));
            return;
        }
        for (i, service) in services.iter().enumerate() {
            if i > 0 {
                divider(ui, palette);
            }
            service_rows(ui, palette, service);
        }
    });
}

fn service_rows(ui: &mut egui::Ui, palette: &Palette, service: &Service) {
    ui.label(
        egui::RichText::new(service.display_name()).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary),
    );
    ui.add_space(2.0);
    if !service.hostname.is_empty() {
        info_row(ui, palette, &t!("tailnet.service_hostname"), &service.hostname);
    }
    if !service.addrs.is_empty() {
        info_row(ui, palette, &t!("tailnet.service_addresses"), &service.addrs.join(", "));
    }
    if !service.ports.is_empty() {
        info_row(ui, palette, &t!("tailnet.service_ports"), &service.ports.join(", "));
    }
}

fn policies_card(app: &KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            card_title(ui, palette, &t!("tailnet.policies_title"));
            widgets::help_icon(ui, palette, &t!("tailnet.policies_help"));
        });
        ui.add_space(8.0);
        let unsupported = t!("tailnet.requires_version", version = tailscale::SYSPOLICY_MIN_VERSION);
        let Some(policies) = available(ui, palette, app.policies.as_ref(), &unsupported) else { return };
        if policies.is_empty() {
            muted(ui, palette, &t!("tailnet.policies_empty"));
            return;
        }
        for policy in policies {
            policy_row(ui, palette, policy);
        }
    });
}

fn policy_row(ui: &mut egui::Ui, palette: &Palette, policy: &PolicySetting) {
    match &policy.value {
        Ok(value) => info_row(ui, palette, &policy.name, value),
        Err(error) => marker_row(ui, palette, &policy.name, palette.danger, error),
    }
    if !policy.origin.is_empty() {
        muted(ui, palette, &t!("tailnet.policy_origin", origin = policy.origin));
        ui.add_space(4.0);
    }
}

fn available<'a, T>(
    ui: &mut egui::Ui,
    palette: &Palette,
    result: Option<&'a Result<Availability<T>, String>>,
    unsupported: &str,
) -> Option<&'a T> {
    match result {
        None => {
            muted(ui, palette, &t!("tailnet.loading"));
            None
        }
        Some(Err(error)) => {
            ui.horizontal_wrapped(|ui| {
                widgets::status_dot(ui, palette.danger, 7.0);
                ui.label(egui::RichText::new(error).size(12.5).color(palette.text_secondary));
            });
            None
        }
        Some(Ok(Availability::Unsupported)) => {
            muted(ui, palette, unsupported);
            None
        }
        Some(Ok(Availability::Available(value))) => Some(value),
    }
}

fn muted(ui: &mut egui::Ui, palette: &Palette, text: &str) {
    ui.label(egui::RichText::new(text).size(12.5).color(palette.text_muted));
}
