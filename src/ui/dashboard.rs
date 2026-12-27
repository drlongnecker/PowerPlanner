use crate::config::{Config, PlanTimeRangeMode, ALL_RETAINED_MINUTES};
use crate::types::AppState;
use crate::ui::{design, report};
use egui::{self, Align, Align2, Color32, Layout, Mesh, Pos2, RichText, Sense, Shape, Stroke, Ui};

const CPU_GRAPH_HEIGHT: f32 = 160.0;
const CPU_GRAPH_Y_MAX: f64 = 100.0;
const CPU_GATE_COLOR: Color32 = design::color::DANGER;
const NOW_BAND_WIDE_THRESHOLD: f32 = 860.0;
const CONFIG_PANEL_WIDE_THRESHOLD: f32 = 760.0;
const CHARTS_WIDE_THRESHOLD: f32 = 760.0;

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::*;
    use crate::types::{CpuHistoryPlanKind, CpuHistoryPoint};
    use chrono::{Duration, Local};

    #[test]
    fn plan_time_breakdown_collapses_single_plan() {
        let now = Local::now();
        let history = vec![
            CpuHistoryPoint {
                ts: now,
                average_percent: 10.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Balanced".into(),
                trigger: "startup".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(30),
                average_percent: 12.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Balanced".into(),
                trigger: "startup".into(),
                energy: None,
            },
        ];

        let breakdown = report::summarize_plan_time(&history);

        assert_eq!(breakdown.len(), 1);
        assert_eq!(breakdown[0].name, "Balanced");
        assert_eq!(breakdown[0].seconds, 30.0);
    }

    #[test]
    fn plan_time_groups_by_plan_and_excludes_downtime() {
        let now = Local::now();
        let mut history = vec![
            CpuHistoryPoint {
                ts: now,
                average_percent: 10.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Balanced".into(),
                trigger: "startup".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(30),
                average_percent: 12.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Balanced".into(),
                trigger: "startup".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(48),
                average_percent: 8.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::LowPower,
                plan_name: "Power saver".into(),
                trigger: "idle".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(60),
                average_percent: 12.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Standard,
                plan_name: "Balanced".into(),
                trigger: "startup".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(78),
                average_percent: 16.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Performance,
                plan_name: "High Performance".into(),
                trigger: "rustc.exe".into(),
                energy: None,
            },
            CpuHistoryPoint {
                ts: now + Duration::seconds(108),
                average_percent: 15.0,
                current_mhz: None,
                base_mhz: None,
                plan_kind: CpuHistoryPlanKind::Performance,
                plan_name: "High Performance".into(),
                trigger: "rustc.exe".into(),
                energy: None,
            },
        ];
        let mut after_downtime = history.last().unwrap().clone();
        after_downtime.ts += Duration::days(1);
        history.push(after_downtime);

        let breakdown = report::summarize_plan_time(&history);

        assert_eq!(breakdown.len(), 3);
        assert_eq!(breakdown[0].name, "Balanced");
        assert_eq!(breakdown[0].seconds, 66.0);
        assert_eq!(breakdown[1].name, "High Performance");
        assert_eq!(breakdown[1].seconds, 30.0);
        assert_eq!(breakdown[2].name, "Power saver");
        assert_eq!(breakdown[2].seconds, 12.0);
    }

    #[test]
    fn format_duration_uses_hours_for_large_values() {
        assert_eq!(format_duration(12_052.0), "3h 20m");
    }

    #[test]
    fn format_duration_uses_days_for_very_large_values() {
        assert_eq!(format_duration(200_000.0), "2d 7h");
    }
}

pub(crate) fn render(
    ui: &mut Ui,
    state: &AppState,
    config: &mut Config,
    reports: &mut report::Reports,
) {
    let usage_minutes = config.general.usage_trend_window_minutes;
    let plan_minutes = match config.general.plan_time_range_mode {
        PlanTimeRangeMode::MatchUsageTrend => usage_minutes,
        PlanTimeRangeMode::AllRetained => ALL_RETAINED_MINUTES,
    };
    let usage_history = reports.view(report::Slot::Usage, usage_minutes, state, ui.ctx());
    let plan_time_history = if plan_minutes == usage_minutes {
        usage_history.clone()
    } else {
        reports.view(report::Slot::PlanTime, plan_minutes, state, ui.ctx())
    };
    let mut dashboard_preferences_changed = false;
    let mut usage_window_minutes = config.general.usage_trend_window_minutes;
    let mut plan_time_range_mode = config.general.plan_time_range_mode;

    crate::ui::padded_page(ui, |ui| {
        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let margin = ((ui.available_width() - 1200.0) / 2.0).max(0.0);
                egui::Frame::none()
                    .inner_margin(egui::Margin::symmetric(margin, 0.0))
                    .show(ui, |ui| {
                        render_now_band(ui, state, config);
                        ui.add_space(design::spacing::SECTION_GAP);
                        render_chart_row(
                            ui,
                            &usage_history,
                            &plan_time_history,
                            config,
                            &mut usage_window_minutes,
                            &mut plan_time_range_mode,
                            &mut dashboard_preferences_changed,
                        );
                        ui.add_space(design::spacing::SECTION_GAP);
                        render_configuration_panel(ui, state, config);
                    });
            });
    });

    if dashboard_preferences_changed {
        config.general.usage_trend_window_minutes = usage_window_minutes;
        config.general.plan_time_range_mode = plan_time_range_mode;
        let _ = crate::config::save(config);
    }
}

fn plan_time_range_selector(
    ui: &mut Ui,
    plan_time_range_mode: &mut PlanTimeRangeMode,
    changed: &mut bool,
) {
    egui::ComboBox::from_id_source("plan_time_range_combo")
        .selected_text(match *plan_time_range_mode {
            PlanTimeRangeMode::MatchUsageTrend => "Match Usage Trend",
            PlanTimeRangeMode::AllRetained => "All retained",
        })
        .width(150.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_value(
                    plan_time_range_mode,
                    PlanTimeRangeMode::MatchUsageTrend,
                    "Match Usage Trend",
                )
                .changed()
            {
                *changed = true;
            }
            if ui
                .selectable_value(
                    plan_time_range_mode,
                    PlanTimeRangeMode::AllRetained,
                    "All retained",
                )
                .changed()
            {
                *changed = true;
            }
        });
}

fn render_chart_row(
    ui: &mut Ui,
    usage_history: &report::View,
    plan_time_history: &report::View,
    config: &Config,
    usage_window_minutes: &mut u64,
    plan_time_range_mode: &mut PlanTimeRangeMode,
    dashboard_preferences_changed: &mut bool,
) {
    let charts_width = ui.available_width();
    if charts_width >= CHARTS_WIDE_THRESHOLD {
        let tile_width = (charts_width - design::spacing::SECTION_GAP) / 2.0;
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.allocate_ui_with_layout(
                egui::vec2(tile_width, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    render_usage_trend_tile(
                        ui,
                        usage_history,
                        config,
                        usage_window_minutes,
                        dashboard_preferences_changed,
                    );
                },
            );
            ui.add_space(design::spacing::SECTION_GAP);
            ui.allocate_ui_with_layout(
                egui::vec2(tile_width, 0.0),
                Layout::top_down(Align::Min),
                |ui| {
                    render_plan_time_tile(
                        ui,
                        plan_time_history,
                        plan_time_range_mode,
                        dashboard_preferences_changed,
                    );
                },
            );
        });
    } else {
        render_usage_trend_tile(
            ui,
            usage_history,
            config,
            usage_window_minutes,
            dashboard_preferences_changed,
        );
        ui.add_space(design::spacing::SECTION_GAP);
        render_plan_time_tile(
            ui,
            plan_time_history,
            plan_time_range_mode,
            dashboard_preferences_changed,
        );
    }
}

fn render_usage_trend_tile(
    ui: &mut Ui,
    usage_history: &report::View,
    config: &Config,
    usage_window_minutes: &mut u64,
    changed: &mut bool,
) {
    design::section_with_header_action(
        ui,
        "Usage Trend",
        "",
        |ui| {
            report::window_selector(ui, "usage_trend_range", usage_window_minutes, changed);
        },
        |ui| {
            usage_history.show(ui, |ui, history| {
                render_cpu_history_chart(ui, history, config);
                ui.add_space(4.0);
                history.coverage(ui);
            });
        },
    );
}

fn render_plan_time_tile(
    ui: &mut Ui,
    plan_time_history: &report::View,
    plan_time_range_mode: &mut PlanTimeRangeMode,
    changed: &mut bool,
) {
    design::section_with_header_action(
        ui,
        "Plan Time",
        "",
        |ui| {
            plan_time_range_selector(ui, plan_time_range_mode, changed);
        },
        |ui| {
            plan_time_history.show(ui, |ui, history| {
                render_plan_time_timeline(ui, history.plan_time());
                ui.add_space(4.0);
                history.coverage(ui);
            });
        },
    );
}

fn now_metric(ui: &mut Ui, label: &str, value: &str, sub: &str, accent: bool) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(label.to_uppercase())
                .size(design::type_size::KICKER)
                .weak(),
        );
        let color = if accent {
            design::color::ACCENT
        } else {
            ui.visuals().text_color()
        };
        ui.label(
            RichText::new(value)
                .size(design::type_size::METRIC_VALUE)
                .monospace()
                .color(color),
        );
        ui.label(
            RichText::new(sub)
                .size(design::type_size::HELP)
                .monospace()
                .weak(),
        );
    });
}

fn now_band_status(ui: &mut Ui, turbo_rescue_enabled: bool, hold_remaining_secs: Option<f32>) {
    ui.horizontal_wrapped(|ui| {
        design::compact_status_badge(ui, "Monitoring", design::StatusKind::Success);
        //ui.add_space(4.0);
        if let Some(r) = hold_remaining_secs.filter(|r| *r > 0.0) {
            design::compact_status_badge(
                ui,
                &format!("Turbo rescue \u{00b7} holding \u{00b7} {r:.0}s"),
                design::StatusKind::Warning,
            );
        } else if turbo_rescue_enabled {
            design::compact_status_badge(ui, "Turbo rescue", design::StatusKind::Success);
        } else {
            design::compact_status_badge(ui, "Turbo rescue", design::StatusKind::Muted);
        }
    });
}

#[derive(Clone, Copy)]
struct CpuAvgMetric<'a> {
    label: &'a str,
    value: &'a str,
    sub: &'a str,
}

fn now_band_metrics(
    ui: &mut Ui,
    speed_value: &str,
    base_sub: &str,
    is_boosted: bool,
    cpu_avg: CpuAvgMetric,
    idle_value: &str,
) {
    ui.spacing_mut().item_spacing.x = 24.0;
    now_metric(ui, "Current Speed", speed_value, base_sub, is_boosted);
    now_metric(ui, cpu_avg.label, cpu_avg.value, cpu_avg.sub, false);
    now_metric(ui, "Idle", idle_value, "resets on input", false);
}

fn render_now_band(ui: &mut Ui, state: &AppState, config: &Config) {
    design::section(ui, "Now", "", |ui| {
        let content_width = ui.available_width();
        let wide = content_width >= NOW_BAND_WIDE_THRESHOLD;

        let is_boosted = match (
            state.cpu_frequency.max_mhz,
            state.cpu_info.as_ref().and_then(|c| c.base_mhz),
        ) {
            (Some(max), Some(base)) => max > base + 10,
            _ => false,
        };
        let speed_value = state
            .cpu_frequency
            .max_mhz
            .map_or_else(|| "\u{2014}".to_string(), format_mhz);
        let base_sub = state
            .cpu_info
            .as_ref()
            .and_then(|c| c.base_mhz)
            .map(|b| {
                if is_boosted {
                    format!("\u{25b2} base {}", format_mhz(b))
                } else {
                    format!("base {}", format_mhz(b))
                }
            })
            .unwrap_or_default();
        let cpu_avg_value = state
            .cpu_average_percent
            .map_or_else(|| "\u{2014}".to_string(), |v| format!("{v:.1}%"));
        let cpu_avg_sub = format!("trigger {}%", config.general.cpu_average_threshold_percent);
        let idle_value = state.idle_for_secs.map_or_else(
            || "\u{2014}".to_string(),
            |v| format!("{:.0}s / {}s", v, config.general.idle_wait_seconds),
        );
        let cpu_avg_window_label = format!(
            "CPU Average \u{00b7} {}s",
            config.general.cpu_average_window_seconds
        );

        if wide {
            ui.horizontal_top(|ui| {
                // min 210px floor; proportional to ~20% of content width at wider sizes
                let left_width = 210.0_f32.max(content_width * 0.20);
                ui.allocate_ui_with_layout(
                    egui::vec2(left_width, 0.0),
                    Layout::top_down(Align::Min),
                    |ui| {
                        now_band_status(
                            ui,
                            config.general.turbo_rescue_enabled,
                            state.hold_remaining_secs,
                        );
                    },
                );
                ui.add_space(16.0);
                let (div_rect, _) = ui.allocate_exact_size(egui::vec2(1.0, 72.0), Sense::hover());
                ui.painter().line_segment(
                    [div_rect.center_top(), div_rect.center_bottom()],
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                ui.add_space(16.0);
                ui.horizontal_top(|ui| {
                    now_band_metrics(
                        ui,
                        &speed_value,
                        &base_sub,
                        is_boosted,
                        CpuAvgMetric {
                            label: &cpu_avg_window_label,
                            value: &cpu_avg_value,
                            sub: &cpu_avg_sub,
                        },
                        &idle_value,
                    );
                });
            });
        } else {
            now_band_status(
                ui,
                config.general.turbo_rescue_enabled,
                state.hold_remaining_secs,
            );
            ui.add_space(12.0);
            ui.horizontal_top(|ui| {
                now_band_metrics(
                    ui,
                    &speed_value,
                    &base_sub,
                    is_boosted,
                    CpuAvgMetric {
                        label: &cpu_avg_window_label,
                        value: &cpu_avg_value,
                        sub: &cpu_avg_sub,
                    },
                    &idle_value,
                );
            });
        }

        ui.add_space(14.0);
        ui.separator();
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Low Power Gates")
                    .size(design::type_size::HELP)
                    .weak(),
            );
            ui.add_space(12.0);
            let input_str = if state.low_power_ready_input {
                "ready"
            } else {
                "waiting"
            };
            let cpu_str = if state.low_power_ready_cpu {
                "ready"
            } else {
                "waiting"
            };
            ui.label(
                RichText::new(format!("input={input_str}  cpu={cpu_str}"))
                    .size(design::type_size::STATUS)
                    .monospace(),
            );
        });
    });
}

fn format_mhz(mhz: u32) -> String {
    if mhz >= 1000 {
        format!("{:.2} GHz", mhz as f32 / 1000.0)
    } else {
        format!("{mhz} MHz")
    }
}

fn render_configuration_panel(ui: &mut Ui, state: &AppState, config: &Config) {
    design::section(ui, "Configuration", "", |ui| {
        let content_width = ui.available_width();
        let two_col = content_width >= CONFIG_PANEL_WIDE_THRESHOLD;

        let power_source = match state.battery.percent {
            None => "Desktop (no battery)".to_string(),
            Some(pct) if state.battery.on_battery => format!("Battery ({pct}%)"),
            Some(pct) => format!("AC ({pct}% battery)"),
        };

        let processor = state.cpu_info.as_ref().map_or_else(
            || "Unavailable".to_string(),
            |c| {
                c.brand.clone()
                // NOTE: If base speed becomes useful to show, use this...
                // let base = c.base_mhz.map(format_mhz).unwrap_or_default();
                // if base.is_empty() {
                //     c.brand.clone()
                // } else {
                //     format!("{} @ {}", c.brand, base)
                // }
            },
        );

        let base_speed = state
            .cpu_info
            .as_ref()
            .and_then(|c| c.base_mhz)
            .map_or_else(|| "Unavailable".to_string(), format_mhz);

        let idle_wait = format!("{}s", config.general.idle_wait_seconds);
        let cpu_window = format!("{}s", config.general.cpu_average_window_seconds);
        let turbo_trigger = format!(
            ">{}%  \u{00b7}  {}s above base",
            config.general.turbo_rescue_cpu_threshold_percent,
            config.general.turbo_rescue_window_seconds
        );

        if two_col {
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(content_width / 2.0 - 12.0);
                    design::info_row(ui, "Power Source", &power_source, true);
                    ui.add_space(2.0);
                    design::info_row(ui, "Processor", &processor, true);
                    ui.add_space(2.0);
                    design::info_row(ui, "Base Speed", &base_speed, true);
                    ui.add_space(2.0);
                });
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    design::info_row(ui, "Idle Wait", &idle_wait, true);
                    ui.add_space(2.0);
                    design::info_row(ui, "CPU Avg Window", &cpu_window, true);
                    ui.add_space(2.0);
                    design::info_row(ui, "Turbo Trigger", &turbo_trigger, true);
                    ui.add_space(2.0);
                });
            });
        } else {
            design::info_row(ui, "Power Source", &power_source, true);
            ui.add_space(2.0);
            design::info_row(ui, "Processor", &processor, true);
            ui.add_space(2.0);
            design::info_row(ui, "Base Speed", &base_speed, true);
            ui.add_space(2.0);
            design::info_row(ui, "Idle Wait", &idle_wait, true);
            ui.add_space(2.0);
            design::info_row(ui, "CPU Avg Window", &cpu_window, true);
            ui.add_space(2.0);
            design::info_row(ui, "Turbo Trigger", &turbo_trigger, true);
            ui.add_space(2.0);
        }
    });
}

fn render_cpu_history_chart(ui: &mut Ui, history: &report::History, config: &Config) {
    let desired_width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(desired_width, CPU_GRAPH_HEIGHT), Sense::hover());
    let painter = ui.painter_at(rect);
    let visuals = ui.visuals();
    painter.rect_filled(rect, design::radius::CONTROL, visuals.extreme_bg_color);
    painter.rect_stroke(
        rect,
        design::radius::CONTROL,
        visuals.widgets.noninteractive.bg_stroke,
    );

    let plot_rect = egui::Rect::from_min_max(
        Pos2::new(rect.left() + 38.0, rect.top() + 12.0),
        Pos2::new(rect.right() - 12.0, rect.bottom() - 12.0),
    );
    let threshold = f64::from(config.general.cpu_average_threshold_percent);
    let to_x = |ts| plot_rect.left() + history.x_fraction(ts) * plot_rect.width();
    let to_y = |value: f64| {
        plot_rect.bottom() - (value / CPU_GRAPH_Y_MAX).clamp(0.0, 1.0) as f32 * plot_rect.height()
    };

    for percent in [0.0, 20.0, 40.0, 60.0, 80.0, 100.0] {
        let y = to_y(percent);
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
            format!("{percent:.0}"),
            egui::TextStyle::Small.resolve(ui.style()),
            design::muted_text(visuals),
        );
    }

    render_cpu_plan_fill(&painter, history, plot_rect, &to_x, &to_y);

    for stroke in [
        Stroke::new(4.0_f32, visuals.extreme_bg_color.gamma_multiply(0.85)),
        Stroke::new(2.0_f32, visuals.text_color()),
    ] {
        history.draw_series(&painter, plot_rect, report::Series::Cpu, to_y, stroke);
    }

    let threshold_y = to_y(threshold);
    painter.line_segment(
        [
            Pos2::new(plot_rect.left(), threshold_y),
            Pos2::new(plot_rect.right(), threshold_y),
        ],
        Stroke::new(1.5_f32, CPU_GATE_COLOR),
    );
    painter.text(
        Pos2::new(plot_rect.left(), threshold_y - 4.0),
        Align2::LEFT_BOTTOM,
        format!("{}%", config.general.cpu_average_threshold_percent),
        egui::TextStyle::Small.resolve(ui.style()),
        CPU_GATE_COLOR,
    );

    if let Some(pointer_pos) = response.hover_pos().filter(|pos| plot_rect.contains(*pos)) {
        let fraction = (pointer_pos.x - plot_rect.left()) / plot_rect.width();
        if let Some(point) = history.hover(fraction, report::Series::Cpu) {
            let position = Pos2::new(to_x(point.ts), to_y(f64::from(point.average_percent)));
            painter.line_segment(
                [
                    Pos2::new(position.x, plot_rect.top()),
                    Pos2::new(position.x, plot_rect.bottom()),
                ],
                Stroke::new(1.0_f32, visuals.widgets.hovered.bg_stroke.color),
            );
            painter.circle_filled(position, 4.5, visuals.text_color());
            response.on_hover_ui_at_pointer(|ui| {
                ui.label(&point.plan_name);
                ui.label(format!("CPU: {:.1}%", point.average_percent));
                ui.label(format!("Trigger: {}", point.trigger));
                ui.label(point.ts.format("%Y-%m-%d %H:%M:%S").to_string());
            });
        }
    }
}

fn render_cpu_plan_fill(
    painter: &egui::Painter,
    history: &report::History,
    plot_rect: egui::Rect,
    to_x: &impl Fn(chrono::DateTime<chrono::Local>) -> f32,
    to_y: &impl Fn(f64) -> f32,
) {
    let columns = (plot_rect.width() * painter.ctx().pixels_per_point()).ceil() as usize;
    let series = history.series(report::Series::Cpu, columns);
    let points = history.points();
    let mut mesh = Mesh::default();
    for pair in series.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        if left.segment != right.segment {
            continue;
        }
        let left_x = to_x(points[left.index].ts);
        let right_x = to_x(points[right.index].ts);
        let fill = points[left.index].plan_kind.color().gamma_multiply(0.9);
        let base = mesh.vertices.len() as u32;
        mesh.colored_vertex(Pos2::new(left_x, plot_rect.bottom()), fill);
        mesh.colored_vertex(Pos2::new(left_x, to_y(left.value)), fill);
        mesh.colored_vertex(Pos2::new(right_x, plot_rect.bottom()), fill);
        mesh.colored_vertex(Pos2::new(right_x, to_y(right.value)), fill);
        mesh.add_triangle(base, base + 1, base + 2);
        mesh.add_triangle(base + 2, base + 1, base + 3);
    }

    if !mesh.is_empty() {
        painter.add(Shape::mesh(mesh));
    }
}

fn render_plan_time_timeline(ui: &mut Ui, breakdown: &[report::PlanTimeSlice]) {
    egui::Frame::none()
        .fill(ui.visuals().extreme_bg_color)
        .stroke(ui.visuals().widgets.noninteractive.bg_stroke)
        .rounding(design::radius::CONTROL)
        .inner_margin(egui::Margin::same(12.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.set_min_height(CPU_GRAPH_HEIGHT - 24.0);
            if breakdown.is_empty() {
                ui.label(
                    RichText::new("Waiting for enough chart history to summarize plan time").weak(),
                );
                return;
            }

            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), Sense::hover());
            let painter = ui.painter_at(rect);
            let total_seconds: f32 = breakdown.iter().map(|slice| slice.seconds).sum();
            let mut x = rect.left();
            for (index, slice) in breakdown.iter().enumerate() {
                let right = if index + 1 == breakdown.len() {
                    rect.right()
                } else {
                    (x + rect.width() * (slice.seconds / total_seconds)).min(rect.right())
                };
                let segment_rect = egui::Rect::from_min_max(
                    Pos2::new(x, rect.top()),
                    Pos2::new(right, rect.bottom()),
                );
                painter.rect_filled(
                    segment_rect,
                    segment_rounding(index, breakdown.len()),
                    slice.color,
                );
                x = right;
            }
            painter.rect_stroke(
                rect,
                design::radius::CONTROL,
                ui.visuals().widgets.noninteractive.bg_stroke,
            );

            ui.add_space(design::spacing::SECTION_GAP);
            for slice in breakdown {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (swatch, _) =
                        ui.allocate_exact_size(egui::vec2(10.0, 10.0), Sense::hover());
                    ui.painter_at(swatch).rect_filled(swatch, 2.0, slice.color);
                    ui.add(
                        egui::Label::new(format!(
                            "{} - {} ({:.0}%)",
                            slice.name,
                            format_duration(slice.seconds),
                            (slice.seconds / total_seconds) * 100.0
                        ))
                        .wrap(),
                    );
                });
            }
        });
}

fn format_duration(seconds: f32) -> String {
    let total_seconds = seconds.round() as i64;
    let total_minutes = total_seconds / 60;
    let total_hours = total_minutes / 60;
    let total_days = total_hours / 24;
    if total_days > 0 {
        let hours = total_hours % 24;
        if hours > 0 {
            return format!("{total_days}d {hours}h");
        }
        return format!("{total_days}d");
    }
    if total_hours > 0 {
        let minutes = total_minutes % 60;
        if minutes > 0 {
            return format!("{total_hours}h {minutes}m");
        }
        return format!("{total_hours}h");
    }
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    if minutes > 0 {
        format!("{minutes}m {seconds}s")
    } else {
        format!("{seconds}s")
    }
}

fn segment_rounding(index: usize, total_segments: usize) -> egui::Rounding {
    if total_segments <= 1 {
        return egui::Rounding::same(6.0);
    }

    let mut rounding = egui::Rounding::same(0.0);
    if index == 0 {
        rounding.nw = 6.0;
        rounding.sw = 6.0;
    }
    if index + 1 == total_segments {
        rounding.ne = 6.0;
        rounding.se = 6.0;
    }
    rounding
}
