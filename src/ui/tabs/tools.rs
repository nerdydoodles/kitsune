use egui::Rounding;
use rust_i18n::t;

use crate::app::{KitsuneApp, ToolRun};
use crate::theme::{family_medium, Palette};
use crate::widgets;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let pinging = app.tool_run == ToolRun::Ping;
    let netchecking = app.tool_run == ToolRun::Netcheck;
    let reporting = app.tool_run == ToolRun::BugReport;
    let tool_busy = app.tool_run != ToolRun::None;

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("tools.ping_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_enabled(!tool_busy, widgets::input::text(&mut app.ping_target, &t!("tools.ping_hint")));
            if pinging {
                ui.spinner();
            } else if ui.add_enabled(!tool_busy && !app.ping_target.is_empty(), egui::Button::new(t!("tools.run"))).clicked() {
                app.dispatch_ping(app.ping_target.clone());
            }
        });
        if !app.ping_output.is_empty() {
            ui.add_space(8.0);
            console(ui, palette, &app.ping_output, 70.0);
        }
    });

    ui.add_space(14.0);

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("tools.netcheck_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(6.0);
        if netchecking {
            ui.spinner();
        } else if ui.add_enabled(!tool_busy, egui::Button::new(t!("tools.run_netcheck"))).clicked() {
            app.dispatch_netcheck();
        }
        if !app.netcheck_output.is_empty() {
            ui.add_space(8.0);
            console(ui, palette, &app.netcheck_output, 120.0);
        }
    });

    ui.add_space(14.0);

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(egui::RichText::new(t!("tools.bug_report_title")).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
        ui.add_space(4.0);
        ui.label(egui::RichText::new(t!("tools.bug_report_body")).size(12.5).color(palette.text_secondary));
        ui.add_space(6.0);
        if reporting {
            ui.spinner();
        } else if ui.add_enabled(!tool_busy, egui::Button::new(t!("tools.copy_bug_report_id"))).clicked() {
            app.dispatch_bug_report();
        }
        if let Some(id) = app.bug_report_id.clone() {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(&id).monospace().size(12.0).color(palette.text_primary));
                if widgets::copy_button(ui, palette, palette.card_bg, false).clicked() {
                    ui.ctx().copy_text(id);
                    app.notify_success(t!("success.bug_report_copied").into_owned());
                }
            });
        }
    });
}

fn console(ui: &mut egui::Ui, palette: &Palette, text: &str, min_height: f32) {
    egui::Frame::none()
        .fill(palette.sidebar_bg)
        .rounding(Rounding::same(8.0))
        .inner_margin(egui::Margin::same(10.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(min_height);
            ui.label(egui::RichText::new(text).monospace().size(12.0).color(palette.text_secondary));
        });
}
