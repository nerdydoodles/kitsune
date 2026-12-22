use rust_i18n::t;

use crate::app::{KitsuneApp, Tab};
use crate::theme::{family_semibold, Palette};

mod chrome;
mod common;
mod modal;
mod sidebar;
mod tabs;

const SIDEBAR_WIDTH: f32 = 236.0;

pub fn draw(app: &mut KitsuneApp, ctx: &egui::Context) {
    let palette = app.palette;

    egui::TopBottomPanel::top("titlebar")
        .exact_height(chrome::TITLEBAR_HEIGHT)
        .frame(egui::Frame::none().fill(palette.sidebar_bg))
        .show_separator_line(false)
        .show(ctx, |ui| chrome::titlebar(ui, &palette));

    egui::TopBottomPanel::bottom("terminal-bar")
        .exact_height(chrome::TERMINAL_BAR_HEIGHT)
        .frame(egui::Frame::none().fill(palette.sidebar_bg))
        .show_separator_line(false)
        .show(ctx, |ui| chrome::terminal_bar(app, ui, &palette));

    if app.terminal_open {
        egui::TopBottomPanel::bottom("terminal-content")
            .resizable(true)
            .default_height(220.0)
            .height_range(120.0..=420.0)
            .frame(egui::Frame::none().fill(palette.sidebar_bg).inner_margin(egui::Margin::symmetric(14.0, 10.0)))
            .show(ctx, |ui| chrome::terminal_content(app, ui, &palette));
    }

    egui::SidePanel::left("sidebar")
        .exact_width(SIDEBAR_WIDTH)
        .resizable(false)
        .frame(egui::Frame::none().fill(palette.sidebar_bg).inner_margin(egui::Margin::symmetric(14.0, 18.0)))
        .show(ctx, |ui| {
            egui::ScrollArea::vertical().show(ui, |ui| sidebar::render(app, ui, &palette));
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::none().fill(palette.app_bg).inner_margin(egui::Margin {
            left: 32.0,
            right: 14.0,
            top: 26.0,
            bottom: 26.0,
        }))
        .show(ctx, |ui| content(app, ui, &palette));

    if let Some(profile) = app.confirm_switch.clone() {
        modal::confirm_switch_modal(app, ctx, &palette, &profile);
    }
    if let Some(profile) = app.confirm_remove.clone() {
        modal::confirm_remove_modal(app, ctx, &palette, &profile);
    }
    if app.confirm_disconnect_open {
        modal::confirm_disconnect_modal(app, ctx, &palette);
    }
    if let Some(entry) = app.confirm_stop_serve.clone() {
        modal::confirm_stop_serve_modal(app, ctx, &palette, &entry);
    }
    if let Some(share) = app.confirm_unshare.clone() {
        modal::confirm_unshare_modal(app, ctx, &palette, &share);
    }

    chrome::resize_handles(ctx);
}

fn content(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let (title, subtitle) = match app.tab {
        Tab::Status => (t!("nav.status"), t!("subtitle.status")),
        Tab::Peers => (t!("nav.peers"), t!("subtitle.peers")),
        Tab::ExitNode => (t!("nav.exit_node"), t!("subtitle.exit_node")),
        Tab::Sharing => (t!("nav.sharing"), t!("subtitle.sharing")),
        Tab::Preferences => (t!("nav.preferences"), t!("subtitle.preferences")),
        Tab::Accounts => (t!("nav.accounts"), t!("subtitle.accounts")),
        Tab::Tailnet => (t!("nav.tailnet"), t!("subtitle.tailnet")),
        Tab::Tools => (t!("nav.tools"), t!("subtitle.tools")),
        Tab::Settings => (t!("nav.settings"), t!("subtitle.settings")),
    };
    ui.label(egui::RichText::new(title.as_ref()).font(egui::FontId::new(24.0, family_semibold())).color(palette.text_primary));
    ui.label(egui::RichText::new(subtitle.as_ref()).size(13.0).color(palette.text_secondary));
    ui.add_space(18.0);

    common::banner(app, ui, palette);

    egui::ScrollArea::vertical().show(ui, |ui| match app.tab {
        Tab::Status => tabs::status::render(app, ui, palette),
        Tab::Peers => tabs::peers::render(app, ui, palette),
        Tab::ExitNode => tabs::exit_node::render(app, ui, palette),
        Tab::Sharing => tabs::sharing::render(app, ui, palette),
        Tab::Preferences => tabs::preferences::render(app, ui, palette),
        Tab::Accounts => tabs::accounts::render(app, ui, palette),
        Tab::Tailnet => tabs::tailnet::render(app, ui, palette),
        Tab::Tools => tabs::tools::render(app, ui, palette),
        Tab::Settings => tabs::settings::render(app, ui, palette),
    });
}
