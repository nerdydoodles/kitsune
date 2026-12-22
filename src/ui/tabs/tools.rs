use egui::{Align, Color32, Layout, Rounding};
use rust_i18n::t;

use crate::app::{KitsuneApp, ToolRun};
use crate::tailscale::{self, DnsQueryResult, DnsResolver, DnsStatus, NetcheckReport, ResolvConfOwner};
use crate::theme::{family_medium, Palette};
use crate::ui::common::{divider, info_row};
use crate::widgets;

const LINUX_DNS_HELP_URL: &str = "https://tailscale.com/kb/1188/linux-dns";
const DERP_LATENCIES_SHOWN: usize = 5;

pub(crate) fn render(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette) {
    let pinging = app.tool_run == ToolRun::Ping;
    let reporting = app.tool_run == ToolRun::BugReport;
    let tool_busy = app.tool_run != ToolRun::None;

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tools.ping_title"));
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
    netcheck_card(app, ui, palette, tool_busy);
    ui.add_space(14.0);
    dns_card(app, ui, palette, tool_busy);
    ui.add_space(14.0);

    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tools.bug_report_title"));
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

fn netcheck_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, tool_busy: bool) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tools.netcheck_title"));
        ui.add_space(6.0);
        if app.tool_run == ToolRun::Netcheck {
            ui.spinner();
        } else if ui.add_enabled(!tool_busy, egui::Button::new(t!("tools.run_netcheck"))).clicked() {
            app.dispatch_netcheck();
        }
        let Some(report) = &app.netcheck else { return };
        ui.add_space(10.0);
        netcheck_summary(ui, palette, report, &mut app.netcheck_show_all_derp);
        ui.add_space(6.0);
        ui.checkbox(&mut app.netcheck_show_raw, t!("tools.netcheck_show_raw"));
        if app.netcheck_show_raw {
            ui.add_space(6.0);
            console(ui, palette, &report.raw, 120.0);
        }
    });
}

fn netcheck_summary(ui: &mut egui::Ui, palette: &Palette, report: &NetcheckReport, show_all: &mut bool) {
    let yes_no = |ok: bool| if ok { (palette.success, t!("tools.yes")) } else { (palette.danger, t!("tools.no")) };
    let (color, text) = yes_no(report.udp);
    marker_row(ui, palette, &t!("tools.netcheck_udp"), color, &text);

    for (label, enabled, address) in
        [(t!("tools.netcheck_ipv4"), report.ipv4, &report.global_v4), (t!("tools.netcheck_ipv6"), report.ipv6, &report.global_v6)]
    {
        let text = match (enabled, address.is_empty()) {
            (true, false) => address.clone(),
            (true, true) => t!("tools.yes").into_owned(),
            (false, _) => t!("tools.no").into_owned(),
        };
        marker_row(ui, palette, &label, if enabled { palette.success } else { palette.text_muted }, &text);
    }

    let (color, text) = match report.mapping_varies_by_dest_ip {
        Some(true) => (palette.warning, t!("tools.netcheck_mapping_varies_yes")),
        Some(false) => (palette.success, t!("tools.no")),
        None => (palette.text_muted, t!("tools.unknown")),
    };
    marker_row(ui, palette, &t!("tools.netcheck_mapping_varies"), color, &text);

    let protocols = report.port_mapping_protocols();
    let protocols = if protocols.is_empty() { t!("tools.none").into_owned() } else { protocols.join(", ") };
    info_row(ui, palette, &t!("tools.netcheck_port_mapping"), &protocols);

    if let Some(captive) = report.captive_portal {
        let (color, text) =
            if captive { (palette.warning, t!("tools.netcheck_captive_detected")) } else { (palette.success, t!("tools.none")) };
        marker_row(ui, palette, &t!("tools.netcheck_captive_portal"), color, &text);
    }

    if let Some(nearest) = report.nearest_derp() {
        let value = format!("{}  ·  {}", nearest.name, t!("tools.millis", ms = format!("{:.0}", nearest.millis)));
        info_row(ui, palette, &t!("tools.netcheck_nearest_derp"), &value);
    }

    let latencies = report.derp_latencies();
    if latencies.is_empty() {
        return;
    }
    divider(ui, palette);
    section_label(ui, palette, &t!("tools.netcheck_derp_latency"));
    let shown = if *show_all { latencies.len() } else { DERP_LATENCIES_SHOWN };
    for latency in latencies.iter().take(shown) {
        info_row(ui, palette, &latency.name, &t!("tools.millis", ms = format!("{:.0}", latency.millis)));
    }
    if latencies.len() > DERP_LATENCIES_SHOWN {
        let label = if *show_all {
            t!("tools.netcheck_show_fewer")
        } else {
            t!("tools.netcheck_show_all", count = latencies.len())
        };
        if ui.button(label).clicked() {
            *show_all = !*show_all;
        }
    }
}

fn dns_card(app: &mut KitsuneApp, ui: &mut egui::Ui, palette: &Palette, tool_busy: bool) {
    widgets::card(palette).show(ui, |ui| {
        ui.set_width(ui.available_width());
        card_title(ui, palette, &t!("tools.dns_title"));
        ui.add_space(8.0);
        match &app.dns_status {
            Some(status) => dns_summary(ui, palette, status),
            None if app.dns_loading => {
                ui.label(egui::RichText::new(t!("tools.dns_loading")).size(12.5).color(palette.text_secondary));
            }
            None => {}
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if app.dns_loading {
                ui.spinner();
            } else if ui.button(t!("tools.refresh")).clicked() {
                app.refresh_dns();
            }
            if ui.button(t!("tools.linux_dns_help")).clicked() {
                let _ = open::that(LINUX_DNS_HELP_URL);
            }
        });

        divider(ui, palette);
        let querying = app.tool_run == ToolRun::DnsQuery;
        ui.horizontal(|ui| {
            let input = ui.add_enabled(!tool_busy, widgets::input::text(&mut app.dns_query_name, &t!("tools.dns_lookup_hint")));
            let valid = tailscale::is_valid_dns_query_name(&app.dns_query_name);
            let submitted = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if querying {
                ui.spinner();
            } else if ui.add_enabled(!tool_busy && valid, egui::Button::new(t!("tools.dns_lookup"))).clicked()
                || (submitted && valid && !tool_busy)
            {
                app.dispatch_dns_query();
            }
        });
        if let Some(answer) = &app.dns_answer {
            ui.add_space(8.0);
            dns_answer(ui, palette, answer);
        }
    });
}

fn dns_summary(ui: &mut egui::Ui, palette: &Palette, status: &DnsStatus) {
    let on_off = |on: bool| if on { (palette.success, t!("tools.on")) } else { (palette.text_muted, t!("tools.off")) };
    let (color, text) = on_off(status.tailscale_dns);
    marker_row(ui, palette, &t!("tools.dns_use_tailscale"), color, &text);

    let Some(tailnet) = &status.current_tailnet else {
        ui.label(egui::RichText::new(t!("tools.dns_not_connected")).size(12.5).color(palette.text_secondary));
        return;
    };
    let (color, text) = on_off(tailnet.magic_dns_enabled);
    marker_row(ui, palette, &t!("tools.dns_magic_dns"), color, &text);
    if !tailnet.magic_dns_suffix.is_empty() {
        info_row(ui, palette, &t!("tools.dns_suffix"), &tailnet.magic_dns_suffix);
    }
    if let Some(owner) = status.resolv_conf {
        let owner = match owner {
            ResolvConfOwner::Tailscale => t!("tools.dns_owner_tailscale"),
            ResolvConfOwner::SystemdResolved => "systemd-resolved".into(),
            ResolvConfOwner::NetworkManager => "NetworkManager".into(),
            ResolvConfOwner::Resolvconf => "resolvconf".into(),
            ResolvConfOwner::Other => t!("tools.dns_owner_other"),
        };
        info_row(ui, palette, &t!("tools.dns_resolv_conf"), &owner);
    }

    let resolvers: Vec<String> = status.resolvers.iter().map(|r| r.addr.clone()).collect();
    list_rows(ui, palette, &t!("tools.dns_resolvers"), &resolvers, &t!("tools.dns_resolvers_default"));
    list_rows(ui, palette, &t!("tools.dns_search_domains"), &status.search_domains, &t!("tools.none"));

    if !status.split_dns_routes.is_empty() {
        divider(ui, palette);
        section_label(ui, palette, &t!("tools.dns_split_routes"));
        for (domain, resolvers) in &status.split_dns_routes {
            info_row(ui, palette, domain, &join_resolvers(resolvers));
        }
    }
}

fn dns_answer(ui: &mut egui::Ui, palette: &Palette, answer: &DnsQueryResult) {
    let (color, text) = match answer.response_code() {
        "Success" if answer.answers.is_empty() => (palette.warning, t!("tools.dns_no_records")),
        "Success" => (palette.success, t!("tools.dns_found")),
        "NameError" => (palette.danger, t!("tools.dns_name_not_found")),
        "ServerFailure" => (palette.danger, t!("tools.dns_server_failure")),
        "Refused" => (palette.danger, t!("tools.dns_refused")),
        other => (palette.danger, other.to_owned().into()),
    };
    marker_row(ui, palette, &t!("tools.dns_result"), color, &text);
    if answer.succeeded() && !answer.answers.is_empty() {
        let records: String =
            answer.answers.iter().map(|a| format!("{:<6} {}", a.record_type(), a.body)).collect::<Vec<_>>().join("\n");
        ui.add_space(4.0);
        console(ui, palette, &records, 0.0);
        ui.add_space(4.0);
    }
    if !answer.resolvers.is_empty() {
        info_row(ui, palette, &t!("tools.dns_answered_by"), &join_resolvers(&answer.resolvers));
    }
}

fn join_resolvers(resolvers: &[DnsResolver]) -> String {
    resolvers.iter().map(|r| r.addr.as_str()).collect::<Vec<_>>().join(", ")
}

fn list_rows(ui: &mut egui::Ui, palette: &Palette, label: &str, values: &[String], empty: &str) {
    if values.is_empty() {
        info_row(ui, palette, label, empty);
    }
    for (i, value) in values.iter().enumerate() {
        info_row(ui, palette, if i == 0 { label } else { "" }, value);
    }
}

fn marker_row(ui: &mut egui::Ui, palette: &Palette, label: &str, color: Color32, value: &str) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(label).size(12.5).color(palette.text_muted).font(egui::FontId::new(12.5, family_medium())));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(egui::RichText::new(value).size(12.5).color(palette.text_primary));
            widgets::status_dot(ui, color, 7.0);
        });
    });
    ui.add_space(2.0);
}

fn card_title(ui: &mut egui::Ui, palette: &Palette, title: &str) {
    ui.label(egui::RichText::new(title).font(egui::FontId::new(14.0, family_medium())).color(palette.text_primary));
}

fn section_label(ui: &mut egui::Ui, palette: &Palette, label: &str) {
    ui.label(egui::RichText::new(label).font(egui::FontId::new(13.0, family_medium())).color(palette.text_primary));
    ui.add_space(4.0);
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
