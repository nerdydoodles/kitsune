use egui::{Align, Color32, CursorIcon, Layout, Rounding, Stroke};
use rust_i18n::t;

use crate::app::{Action, KitsuneApp};
use crate::tailscale::{self, CountryGroup, PeerStatus};
use crate::theme::{family_medium, Palette};
use crate::ui::common::{empty_state, pin_button};
use crate::widgets;
use crate::widgets::icon::{self, Icon};

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let Some(status) = app.status.clone() else {
        ui.label(egui::RichText::new(t!("common.loading_status")).color(palette.text_secondary));
        return;
    };
    let current = status.active_exit_node().map(|p| p.display_name().to_owned());
    let auto = app.prefs.as_ref().is_some_and(|p| p.uses_auto_exit_node());
    let candidates = status.exit_node_candidates();
    let located = status.location_exit_nodes();

    selectable_row(app, ui, palette, current.is_none() && !auto, None, (&t!("exit_node.none_title"), &t!("exit_node.none_subtitle")), |app| {
        app.dispatch(Action::SetExitNode(None));
    });
    ui.add_space(8.0);

    if !candidates.is_empty() {
        let auto_subtitle = match (auto, current.as_deref(), app.exit_node_suggestion.as_deref()) {
            (true, Some(using), _) => t!("exit_node.auto_using", name = using),
            (_, _, Some(suggested)) => t!("exit_node.auto_suggested", name = suggested),
            _ => t!("exit_node.auto_subtitle"),
        };
        selectable_row(app, ui, palette, auto, None, (&t!("exit_node.auto_title"), &auto_subtitle), |app| {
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
        for peer in app.pinned_first(status.own_exit_nodes()) {
            let selected = !auto && current.as_deref() == Some(peer.display_name());
            let host = peer.display_name().to_owned();
            let ip = peer.primary_ip().to_owned();
            let host_for_click = host.clone();
            selectable_row(app, ui, palette, selected, Some(&peer.id), (&host, &ip), move |app| {
                app.dispatch(Action::SetExitNode(Some(host_for_click)));
            });
            ui.add_space(8.0);
        }
    }

    if !located.is_empty() {
        let selected = current.as_deref().filter(|_| !auto);
        location_section(app, ui, palette, &located, status.active_exit_node(), selected);
    }
}

fn location_section(
    app: &mut KitsuneApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    located: &[&PeerStatus],
    active: Option<&PeerStatus>,
    selected: Option<&str>,
) {
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(t!("exit_node.mullvad_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(widgets::input::text(&mut app.exit_node_filter, &t!("exit_node.mullvad_search_hint")));
        });
    });
    ui.add_space(10.0);

    let query = app.exit_node_filter.trim().to_lowercase();
    let groups = tailscale::group_by_location(located, &query);
    if groups.is_empty() {
        empty_state(ui, palette, &t!("exit_node.no_matches"));
        return;
    }
    for country in &groups {
        let in_use = active.is_some_and(|a| country.cities.iter().any(|c| c.nodes.iter().any(|n| n.id == a.id)));
        let id = ui.make_persistent_id(("location-country", &country.country, &query));
        let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, in_use || !query.is_empty());
        if country_header(ui, palette, country, in_use, state.is_open()).clicked() {
            state.toggle(ui);
        }
        ui.add_space(8.0);
        state.show_body_unindented(ui, |ui| {
            egui::Frame::none().inner_margin(egui::Margin { left: 18.0, ..Default::default() }).show(ui, |ui| {
                for city in &country.cities {
                    let best = city.best().display_name().to_owned();
                    let in_city = selected.and_then(|name| city.nodes.iter().find(|n| n.display_name() == name));
                    let subtitle = match (in_city, city.nodes.len()) {
                        (Some(node), _) => node.display_name().to_owned(),
                        (None, 1) => best.clone(),
                        (None, count) => t!("exit_node.city_servers", count = count).into_owned(),
                    };
                    selectable_row(app, ui, palette, in_city.is_some(), None, (&city.city, &subtitle), move |app| {
                        app.dispatch(Action::SetExitNode(Some(best)));
                    });
                    ui.add_space(8.0);
                }
            });
        });
    }
}

fn country_header(ui: &mut egui::Ui, palette: &Palette, country: &CountryGroup, in_use: bool, open: bool) -> egui::Response {
    let response = widgets::card(palette)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let caret = if open { Icon::ChevronDown } else { Icon::ChevronRight };
                icon::paint(ui, caret, palette.text_secondary, palette.card_bg, 13.0);
                ui.label(egui::RichText::new(&country.country).font(egui::FontId::new(13.5, family_medium())).color(palette.text_primary));
                ui.label(egui::RichText::new(country.node_count().to_string()).size(11.5).color(palette.text_secondary));
                if in_use {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(egui::RichText::new(t!("exit_node.in_use")).size(12.0).color(palette.text_secondary));
                        widgets::status_dot(ui, palette.success, 7.0);
                    });
                }
            });
        })
        .response
        .interact(egui::Sense::click());
    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    response
}

fn selectable_row(
    app: &mut KitsuneApp,
    ui: &mut egui::Ui,
    palette: &Palette,
    selected: bool,
    pin: Option<&str>,
    (title, subtitle): (&str, &str),
    on_click: impl FnOnce(&mut KitsuneApp),
) {
    let frame = if selected {
        egui::Frame::none().fill(palette.accent).stroke(Stroke::new(1.0_f32, palette.accent))
    } else {
        egui::Frame::none().fill(palette.card_bg).stroke(Stroke::new(1.0_f32, palette.border))
    }
    .rounding(Rounding::same(10.0))
    .inner_margin(egui::Margin::symmetric(14.0, 10.0));

    let (title_color, subtitle_color) = if selected {
        (palette.accent_contrast, Color32::from_rgba_unmultiplied(0xFF, 0xFF, 0xFF, 0xC8))
    } else {
        (palette.text_primary, palette.text_secondary)
    };
    let mut pin_hovered = false;
    let response = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(title).font(egui::FontId::new(13.5, family_medium())).color(title_color));
                    ui.label(egui::RichText::new(subtitle).size(11.5).color(subtitle_color));
                });
                if let Some(id) = pin {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        pin_hovered = pin_button(ui, palette, app.is_pinned(id), subtitle_color).hovered();
                    });
                }
            });
        })
        .response
        .interact(egui::Sense::click());

    if response.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    // ! The row's own click sense is registered after the star inside it, so
    // egui hands every click to the row; the star is told apart by hover.
    if response.clicked() {
        match pin.filter(|_| pin_hovered) {
            Some(id) => app.toggle_pin(id),
            None if !app.busy => on_click(app),
            None => {}
        }
    }
}
