use egui::{Align, CursorIcon, Layout};
use rust_i18n::t;

use crate::app::{KitsuneApp, Tab};
use crate::tailscale::{self, PeerConnection, PeerStatus};
use crate::theme::{family_medium, Palette};
use crate::ui::common::{empty_state, info_row, pin_button};
use crate::widgets;

const COPIED_FEEDBACK: std::time::Duration = std::time::Duration::from_millis(1500);

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some(status) = app.status.clone() else {
        ui.label(egui::RichText::new(t!("common.loading_status")).color(palette.text_secondary));
        return;
    };

    let peers = app.pinned_first(status.peers_sorted());
    if peers.is_empty() {
        empty_state(ui, palette, &t!("peers.empty"));
        return;
    }

    ui.horizontal(|ui| {
        ui.add(widgets::input::text(&mut app.peer_filter, &t!("peers.search_hint")));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            widgets::toggle_switch(ui, palette, &mut app.show_offline_peers);
            ui.label(egui::RichText::new(t!("peers.show_offline")).size(12.5).color(palette.text_secondary));
        });
    });
    ui.add_space(10.0);

    let visible: Vec<&PeerStatus> = peers.into_iter().filter(|p| (app.show_offline_peers || p.online) && p.matches(&app.peer_filter)).collect();
    if visible.is_empty() {
        empty_state(ui, palette, &t!("peers.no_matches"));
        return;
    }
    for peer in visible {
        peer_row(app, ui, palette, peer);
        ui.add_space(8.0);
    }
}

fn peer_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, peer: &PeerStatus) {
    let expanded = app.expanded_peer.as_deref() == Some(peer.id.as_str());
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let dot = if peer.online { palette.success } else { palette.text_muted };
            widgets::status_dot(ui, dot, 8.0);
            ui.add_space(4.0);
            let header = ui
                .vertical(|ui| {
                    ui.label(egui::RichText::new(peer.display_name()).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(format!("{}  ·  {}", peer.primary_ip(), peer.os)).size(11.5).color(palette.text_secondary));
                        if let Some(connection) = peer.connection() {
                            ui.add_space(4.0);
                            let (color, label) = connection_marker(palette, connection);
                            tag(ui, palette, color, &label);
                        }
                    });
                })
                .response
                .interact(egui::Sense::click());
            if header.hovered() {
                ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
            }
            if header.clicked() {
                app.expanded_peer = if expanded { None } else { Some(peer.id.clone()) };
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if pin_button(ui, palette, app.is_pinned(&peer.id), palette.text_secondary).clicked() {
                    app.toggle_pin(&peer.id);
                }
                if ui.add_enabled(!app.busy, egui::Button::new(t!("peers.ping"))).clicked() {
                    app.tab = Tab::Tools;
                    app.ping_target = peer.display_name().to_owned();
                    app.dispatch_ping(peer.display_name().to_owned());
                }
                let send = ui.add_enabled(!app.picking && peer.can_receive_files(), egui::Button::new(t!("peers.send_file")));
                if let Some(reason) = peer.no_file_sharing_reason() {
                    send.on_disabled_hover_text(reason);
                } else if send.clicked() {
                    app.pick_files_to_send(peer.file_target().to_owned());
                }
                if peer.expired {
                    tag(ui, palette, palette.danger, &t!("peers.key_expired_tag"));
                }
                if peer.exit_node_option {
                    tag(ui, palette, palette.accent, &t!("peers.exit_node_tag"));
                }
            });
        });
        if expanded {
            ui.add_space(10.0);
            details(app, ui, palette, peer);
        }
    });
}

fn tag(ui: &mut egui::Ui, palette: &Palette, color: egui::Color32, label: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        widgets::status_dot(ui, color, 7.0);
        ui.label(egui::RichText::new(label).size(12.0).color(palette.text_secondary));
    });
}

fn connection_marker(palette: &Palette, connection: PeerConnection<'_>) -> (egui::Color32, String) {
    match connection {
        PeerConnection::Direct(_) => (palette.success, t!("peers.conn_direct").into_owned()),
        PeerConnection::PeerRelay(_) => (palette.warning, t!("peers.conn_peer_relay").into_owned()),
        PeerConnection::Derp(relay) => (palette.warning, t!("peers.conn_relayed", relay = relay).into_owned()),
        PeerConnection::Idle => (palette.text_muted, t!("peers.conn_idle").into_owned()),
    }
}

fn connection_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, peer: &PeerStatus, connection: PeerConnection<'_>) {
    let value = match connection {
        PeerConnection::Direct(addr) => t!("peers.conn_direct_detail", addr = addr),
        PeerConnection::PeerRelay(addr) => t!("peers.conn_peer_relay_detail", addr = addr),
        PeerConnection::Derp(relay) => t!("peers.conn_relayed_detail", relay = relay),
        PeerConnection::Idle => t!("peers.conn_idle_detail"),
    };
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t!("peers.connection")).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if !matches!(connection, PeerConnection::Direct(_))
                && ui
                    .add_enabled(!app.busy, egui::Button::new(t!("peers.try_direct")))
                    .on_hover_text(t!("peers.try_direct_help"))
                    .clicked()
            {
                app.tab = Tab::Tools;
                app.ping_target = peer.display_name().to_owned();
                app.dispatch_try_direct(peer.display_name().to_owned());
            }
            ui.label(egui::RichText::new(value).size(12.5).color(palette.text_primary));
        });
    });
    ui.add_space(2.0);
}

fn details(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, peer: &PeerStatus) {
    if let Some(connection) = peer.connection() {
        connection_row(app, ui, palette, peer, connection);
    }
    if !peer.magic_dns_name().is_empty() {
        copy_row(app, ui, palette, &t!("peers.magic_dns"), peer.magic_dns_name());
    }
    for (i, ip) in peer.tailscale_ips.iter().enumerate() {
        let label = if i == 0 { t!("status.ips") } else { "".into() };
        copy_row(app, ui, palette, &label, ip);
    }
    info_row(ui, palette, &t!("peers.os"), &peer.os);
    if let Some(days) = peer.key_expires_in_days(tailscale::unix_now()) {
        let value = match days {
            d if d < 0 => t!("status.key_expired"),
            0 => t!("status.key_expires_today"),
            d => t!("status.key_expires_in", days = d),
        };
        info_row(ui, palette, &t!("status.key_expiry"), &value);
    }
}

fn copy_row(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let just_copied = app.copied_ip.as_ref().is_some_and(|(copied, at)| copied == value && at.elapsed() < COPIED_FEEDBACK);
            if widgets::copy_button(ui, palette, palette.card_bg, just_copied).clicked() {
                ui.ctx().copy_text(value.to_owned());
                app.copied_ip = Some((value.to_owned(), std::time::Instant::now()));
            }
            ui.add_space(6.0);
            ui.label(egui::RichText::new(value).size(12.5).color(palette.text_primary));
        });
    });
    ui.add_space(2.0);
}
