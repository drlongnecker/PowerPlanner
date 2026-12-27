use crate::config::{Config, PowerUsageRangeMode, ALL_RETAINED_MINUTES};
use crate::types::{AppState, CpuHistoryPlanKind, CpuHistoryPoint};
use crate::ui::{design, report};
use egui::{self, Align2, Color32, Pos2, RichText, Sense, Stroke, Ui};

const POWER_GRAPH_HEIGHT: f32 = 380.0;
const DETAILS_WIDTH: f32 = 300.0;
const GAP: f32 = design::spacing::SECTION_GAP;

pub(crate) fn render(
    ui: &mut Ui,
    state: &AppState,
    config: &mut Config,
    reports: &mut report::Reports,
) {
    let mut changed = false;
    let mut usage_window_minutes = config.general.usage_trend_window_minutes;
    let mut range_mode = config.general.power_usage_range_mode;
    let minutes = match range_mode {
        PowerUsageRangeMode::RecentMinutes => usage_window_minutes,
        PowerUsageRangeMode::AllRetained => ALL_RETAINED_MINUTES,
    };
    let report = config
        .general
        .energy_estimates_enabled
        .then(|| reports.view(report::Slot::Power, minutes, state, ui.ctx()));

    crate::ui::padded_page(ui, |ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            design::section_with_header_action(
                ui,
                "Power Usage",
                "Modeled CPU package power and electricity cost.",
                |ui| {
                    if config.general.energy_estimates_enabled {
                        usage_range_selector(ui, &mut range_mode, &mut changed);
                        if range_mode == PowerUsageRangeMode::RecentMinutes {
                            report::window_selector(
                                ui,
                                "power_window",
                                &mut usage_window_minutes,
                                &mut changed,
                            );
                        }
                    }
                },
                |ui| {
                    if !config.general.energy_estimates_enabled {
                        ui.label(
                            RichText::new("Estimated CPU power is disabled in Settings > Energy.")
                                .weak()
                                .size(design::type_size::HELP),
                        );
                        return;
                    }

                    let Some(report) = &report else {
                        return;
                    };
                    report.show(ui, |ui, history| {
                        render_callouts(ui, history);
                        ui.add_space(design::spacing::ROW_GAP);
                        render_chart_legend(ui);
                        ui.add_space(design::spacing::ROW_GAP);
                        let available = ui.available_width();
                        if available >= DETAILS_WIDTH + GAP + 400.0 {
                            let chart_width = available - GAP - DETAILS_WIDTH;
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                let selected = ui
                                    .allocate_ui(
                                        egui::vec2(chart_width, POWER_GRAPH_HEIGHT),
                                        |ui| {
                                            render_power_usage_chart(
                                                ui,
                                                history,
                                                POWER_GRAPH_HEIGHT,
                                            )
                                        },
                                    )
                                    .inner;
                                ui.add_space(GAP);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(DETAILS_WIDTH, POWER_GRAPH_HEIGHT),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| render_sample_details(ui, history, selected),
                                );
                            });
                        } else {
                            let selected =
                                render_power_usage_chart(ui, history, POWER_GRAPH_HEIGHT);
                            ui.add_space(design::spacing::ROW_GAP);
                            render_sample_details(ui, history, selected);
                        }
                        ui.add_space(4.0);
                        history.coverage(ui);
                    });
                },
            );
        });
    });

    if changed {
        config.general.usage_trend_window_minutes = usage_window_minutes;
        config.general.power_usage_range_mode = range_mode;
        let _ = crate::config::save(config);
    }
}

fn usage_range_selector(ui: &mut Ui, range_mode: &mut PowerUsageRangeMode, changed: &mut bool) {
    egui::ComboBox::from_id_source("power_usage_range_combo")
        .selected_text(match *range_mode {
            PowerUsageRangeMode::RecentMinutes => "Recent",
            PowerUsageRangeMode::AllRetained => "All retained",
        })
        .width(124.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_value(range_mode, PowerUsageRangeMode::RecentMinutes, "Recent")
                .changed()
            {
                *changed = true;
            }
            if ui
                .selectable_value(range_mode, PowerUsageRangeMode::AllRetained, "All retained")
                .changed()
            {
                *changed = true;
            }
        });
}

fn render_callouts(ui: &mut Ui, history: &report::History) {
    if let Some(summary) = history.energy_summary() {
        let tiles = [
            ("Current", format!("{:.0} W", summary.latest_watts)),
            ("Average", format!("{:.0} W", summary.average_watts)),
            ("Peak", format!("{:.0} W", summary.peak_watts)),
            ("Energy", format!("{:.3} kWh", summary.estimated_kwh)),
            ("Cost", format_money(summary.estimated_cost_usd)),
            ("Savings", format_money(summary.estimated_savings_usd)),
        ];
        ui.horizontal_wrapped(|ui| {
            for (label, value) in tiles {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(label).weak().size(design::type_size::HELP));
                    ui.label(RichText::new(value).strong().size(design::type_size::LABEL));
                });
                ui.add_space(design::spacing::ROW_GAP);
            }
        });
    } else {
        ui.label(
            RichText::new("Waiting for estimated CPU power samples.")
                .weak()
                .size(design::type_size::HELP),
        );
    }
}

fn render_power_usage_chart<'a>(
    ui: &mut Ui,
    history: &'a report::History,
    height: f32,
) -> Option<&'a CpuHistoryPoint> {
    let desired_width = ui.available_width().max(160.0);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(desired_width, height), Sense::hover());
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, design::radius::CONTROL, visuals.extreme_bg_color);
    painter.rect_stroke(
        rect,
        design::radius::CONTROL,
        visuals.widgets.noninteractive.bg_stroke,
    );

    let plot_rect = egui::Rect::from_min_max(
        Pos2::new(rect.left() + 48.0, rect.top() + 22.0),
        Pos2::new(rect.right() - 42.0, rect.bottom() - 14.0),
    );
    let y_max = nice_watt_ceiling(history.energy_summary().map_or(0.0, |summary| {
        summary.peak_watts.max(summary.peak_baseline_watts)
    }));
    let watts_to_y = |value: f64| {
        plot_rect.bottom() - (value / y_max).clamp(0.0, 1.0) as f32 * plot_rect.height()
    };
    let cpu_to_y = |value: f64| {
        plot_rect.bottom() - (value / 100.0).clamp(0.0, 1.0) as f32 * plot_rect.height()
    };

    for fraction in [0.0_f64, 0.25, 0.5, 0.75, 1.0] {
        let watts = y_max * fraction;
        let y = watts_to_y(watts);
        painter.line_segment(
            [
                Pos2::new(plot_rect.left(), y),
                Pos2::new(plot_rect.right(), y),
            ],
            Stroke::new(
                1.0_f32,
                visuals
                    .widgets
                    .noninteractive
                    .bg_stroke
                    .color
                    .gamma_multiply(0.45),
            ),
        );
        painter.text(
            Pos2::new(plot_rect.left() - 8.0, y),
            Align2::RIGHT_CENTER,
            format!("{watts:.0}"),
            egui::TextStyle::Small.resolve(ui.style()),
            design::muted_text(visuals),
        );
        painter.text(
            Pos2::new(plot_rect.right() + 8.0, y),
            Align2::LEFT_CENTER,
            format!("{:.0}%", fraction * 100.0),
            egui::TextStyle::Small.resolve(ui.style()),
            design::muted_text(visuals),
        );
    }

    let watts_color = CpuHistoryPlanKind::Performance.color();
    history.draw_series(
        &painter,
        plot_rect,
        report::Series::Baseline,
        watts_to_y,
        Stroke::new(1.5_f32, design::color::WARNING),
    );
    history.draw_series(
        &painter,
        plot_rect,
        report::Series::Watts,
        watts_to_y,
        Stroke::new(2.2_f32, watts_color),
    );
    history.draw_series(
        &painter,
        plot_rect,
        report::Series::Cpu,
        cpu_to_y,
        Stroke::new(1.4_f32, visuals.text_color().gamma_multiply(0.72_f32)),
    );

    painter.text(
        Pos2::new(plot_rect.left(), plot_rect.top() - 2.0),
        Align2::LEFT_BOTTOM,
        "watts",
        egui::TextStyle::Small.resolve(ui.style()),
        design::muted_text(visuals),
    );
    painter.text(
        Pos2::new(plot_rect.right(), plot_rect.top() - 2.0),
        Align2::RIGHT_BOTTOM,
        "CPU avg",
        egui::TextStyle::Small.resolve(ui.style()),
        design::muted_text(visuals),
    );

    let selected = response
        .hover_pos()
        .filter(|pos| plot_rect.contains(*pos))
        .and_then(|pos| {
            let fraction = (pos.x - plot_rect.left()) / plot_rect.width();
            history.hover(fraction, report::Series::Watts)
        });
    if let Some((point, energy)) = selected
        .or_else(|| history.latest_energy())
        .and_then(|point| point.energy.map(|energy| (point, energy)))
    {
        let x = plot_rect.left() + history.x_fraction(point.ts) * plot_rect.width();
        if selected.is_some() {
            painter.line_segment(
                [
                    Pos2::new(x, plot_rect.top()),
                    Pos2::new(x, plot_rect.bottom()),
                ],
                Stroke::new(1.0_f32, visuals.widgets.hovered.bg_stroke.color),
            );
        }
        painter.circle_filled(
            Pos2::new(x, watts_to_y(energy.estimated_watts)),
            4.5,
            watts_color,
        );
    }
    selected
}

fn render_chart_legend(ui: &mut Ui) {
    ui.horizontal_wrapped(|ui| {
        legend_item(
            ui,
            CpuHistoryPlanKind::Performance.color(),
            "Estimated CPU watts",
        );
        legend_item(ui, design::color::WARNING, "Performance baseline watts");
        legend_item(
            ui,
            ui.visuals().text_color().gamma_multiply(0.72),
            "CPU average",
        );
    });
}

fn legend_item(ui: &mut Ui, color: Color32, label: &str) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(18.0, 10.0), Sense::hover());
    ui.painter().line_segment(
        [
            Pos2::new(rect.left(), rect.center().y),
            Pos2::new(rect.right(), rect.center().y),
        ],
        Stroke::new(2.0_f32, color),
    );
    ui.label(RichText::new(label).weak().size(design::type_size::HELP));
    ui.add_space(8.0);
}

fn render_sample_details(
    ui: &mut Ui,
    history: &report::History,
    selected: Option<&CpuHistoryPoint>,
) {
    egui::Frame::none()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .rounding(design::radius::CONTROL)
        .inner_margin(egui::Margin::symmetric(12.0, 8.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if let Some(point) = selected.or_else(|| history.latest_energy()) {
                let Some(energy) = point.energy else {
                    ui.label(
                        RichText::new("No estimated energy data for this sample.")
                            .weak()
                            .size(design::type_size::HELP),
                    );
                    return;
                };
                ui.scope(|ui| {
                    ui.spacing_mut().item_spacing.y = 3.0;
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.strong(if selected.is_some() {
                        "Selected sample"
                    } else {
                        "Latest energy sample"
                    });
                    for (label, value) in [
                        (
                            "Timestamp",
                            point.ts.format("%Y-%m-%d %H:%M:%S").to_string(),
                        ),
                        ("Plan", point.plan_name.clone()),
                        ("Trigger", point.trigger.clone()),
                        ("CPU speed", format_speed_pair(point)),
                        ("Est. CPU power", format!("{:.1} W", energy.estimated_watts)),
                        ("CPU average", format!("{:.1}%", point.average_percent)),
                        ("Est. cost", format_money(energy.estimated_cost_usd)),
                        ("Est. savings", format_money(energy.estimated_savings_usd)),
                    ] {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(RichText::new(label).weak().size(design::type_size::HELP));
                            ui.label(RichText::new(value).size(design::type_size::HELP));
                        });
                    }
                });
            } else {
                ui.label(
                    RichText::new("No estimated energy samples in this range.")
                        .weak()
                        .size(design::type_size::HELP),
                );
            }
        });
}

fn nice_watt_ceiling(watts: f64) -> f64 {
    if watts <= 25.0 {
        25.0
    } else if watts <= 50.0 {
        50.0
    } else if watts <= 100.0 {
        100.0
    } else if watts <= 150.0 {
        150.0
    } else if watts <= 250.0 {
        250.0
    } else {
        (watts / 100.0).ceil() * 100.0
    }
}

fn format_money(value: f64) -> String {
    format!("${value:.3}")
}

fn format_speed_pair(point: &CpuHistoryPoint) -> String {
    match (point.current_mhz, point.base_mhz) {
        (Some(current), Some(base)) => {
            format!("{} / {} base", format_mhz(current), format_mhz(base))
        }
        (Some(current), None) => format_mhz(current),
        _ => "Unavailable".to_string(),
    }
}

fn format_mhz(mhz: u32) -> String {
    if mhz >= 1000 {
        format!("{:.2} GHz", mhz as f32 / 1000.0)
    } else {
        format!("{mhz} MHz")
    }
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use crate::types::{CpuHistoryEnergyEstimate, CpuHistoryPlanKind, CpuHistoryPoint};
    use chrono::{Duration, Local};

    #[test]
    fn power_usage_summary_totals_estimated_cost_and_savings() {
        let now = Local::now();
        let mut history = vec![
            point(now, 10.0, 900, 18.0, 0.000_022_5, 0.000_133_75),
            point(
                now + Duration::seconds(30),
                15.0,
                3500,
                32.0,
                0.000_04,
                0.000_116_25,
            ),
        ];
        let mut missing = history[0].clone();
        missing.ts += Duration::days(1);
        missing.energy = None;
        history.push(missing);

        let summary = report::summarize_power(&history).unwrap();

        assert_eq!(summary.sample_count, 2);
        assert_eq!(summary.latest_watts, 32.0);
        assert_eq!(summary.average_watts, 25.0);
        assert_eq!(summary.peak_watts, 32.0);
        assert_eq!(summary.peak_baseline_watts, 125.0);
        assert!((summary.estimated_kwh - 0.000_3).abs() < 1e-9);
        assert!((summary.estimated_cost_usd - 0.000_062_5).abs() < 0.000_000_1);
        assert!((summary.estimated_savings_usd - 0.000_25).abs() < 0.000_000_1);
    }

    #[test]
    fn format_money_uses_dollars_for_sub_cent_values() {
        assert_eq!(format_money(0.000_625), "$0.001");
        assert_eq!(format_money(0.0125), "$0.013");
    }

    fn point(
        ts: chrono::DateTime<Local>,
        average_percent: f32,
        current_mhz: u32,
        estimated_watts: f64,
        estimated_cost_usd: f64,
        estimated_savings_usd: f64,
    ) -> CpuHistoryPoint {
        CpuHistoryPoint {
            ts,
            average_percent,
            current_mhz: Some(current_mhz),
            base_mhz: Some(3500),
            plan_kind: CpuHistoryPlanKind::Standard,
            plan_name: "Balanced".into(),
            trigger: "standard".into(),
            energy: Some(CpuHistoryEnergyEstimate {
                estimated_watts,
                estimated_kwh: 0.000_15,
                estimated_cost_usd,
                baseline_watts: 125.0,
                baseline_cost_usd: 0.000_156_25,
                estimated_savings_usd,
            }),
        }
    }
}
