use egui::{Align, Color32, CursorIcon, Layout, Rounding, Stroke};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::tailscale;
use crate::theme::{family_medium, Palette};
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some(status) = app.status.clone() else {
        ui.label(egui::RichText::new(t!("common.loading_status")).color(palette.text_secondary));
        return;
    };
    let current = status.active_exit_node().map(|p| p.display_name().to_owned());
    let auto = app.prefs.as_ref().is_some_and(|p| p.uses_auto_exit_node());
    let candidates = status.exit_node_candidates();

    selectable_row(app, ui, palette, current.is_none() && !auto, &t!("exit_node.none_title"), &t!("exit_node.none_subtitle"), |app| {
        app.dispatch(Action::SetExitNode(None));
    });
    ui.add_space(8.0);

    if !candidates.is_empty() {
        let auto_subtitle = match (auto, current.as_deref(), app.exit_node_suggestion.as_deref()) {
            (true, Some(using), _) => t!("exit_node.auto_using", name = using),
            (_, _, Some(suggested)) => t!("exit_node.auto_suggested", name = suggested),
            _ => t!("exit_node.auto_subtitle"),
        };
        selectable_row(app, ui, palette, auto, &t!("exit_node.auto_title"), &auto_subtitle, |app| {
            app.dispatch(Action::SetExitNode(Some(tailscale::AUTO_EXIT_NODE.to_owned())));
        });
        ui.add_space(8.0);
    }

    if let Some(prefs) = app.prefs.clone() {
        widgets::card(palette).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(t!("exit_node.allow_lan_title")).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
                    ui.label(egui::RichText::new(t!("exit_node.allow_lan_subtitle")).size(11.5).color(palette.text_secondary));
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut allow_lan = prefs.exit_node_allow_lan_access;
                    if widgets::toggle_switch(ui, palette, &mut allow_lan).changed() {
                        app.set_bool_pref("exit-node-allow-lan-access", allow_lan);
                    }
                });
            });
        });
        ui.add_space(8.0);
    }

    if candidates.is_empty() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.label(egui::RichText::new(t!("exit_node.no_candidates")).size(12.5).color(palette.text_secondary));
            widgets::help_icon(ui, palette, &t!("exit_node.no_candidates_help"));
        });
    } else {
        for peer in candidates {
            let selected = !auto && current.as_deref() == Some(peer.display_name());
            let host = peer.display_name().to_owned();
            let ip = peer.primary_ip().to_owned();
            let host_for_click = host.clone();
            selectable_row(app, ui, palette, selected, &host, &ip, move |app| {
                app.dispatch(Action::SetExitNode(Some(host_for_click)));
            });
            ui.add_space(8.0);
        }
    }
}

fn selectable_row(
    app: &mut KitsuneApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    selected: bool,
    title: &str,
    subtitle: &str,
    on_click: impl FnOnce(&mut KitsuneApp),
) {
    let frame = if selected {
        egui::Frame::none().fill(palette.accent).stroke(Stroke::new(1.0_f32, palette.accent))
    } else {
        egui::Frame::none().fill(palette.card_bg).stroke(Stroke::new(1.0_f32, palette.border))
    }
    .rounding(Rounding::same(10.0))
    .inner_margin(egui::Margin::symmetric(14.0, 10.0));

    let response = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    let (title_color, subtitle_color) = if selected {
                        (palette.accent_contrast, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xC8))
                    } else {
                        (palette.text_primary, palette.text_secondary)
                    };
                    ui.label(egui::RichText::new(title).font(egui::FontId::new(13.5, family_medium())).color(title_color));
                    ui.label(egui::RichText::new(subtitle).size(11.5).color(subtitle_color));
                });
            });
        })
        .response
        .interact(egui::Sense::click());

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    if response.clicked() && !app.busy {
        on_click(app);
    }
}
