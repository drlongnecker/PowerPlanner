use crate::automation::Automation;
use crate::config::Config;
use crate::scheduler::{Action, Status};
use crate::types::{
    AppState, CpuInfo, CpuTopologyKind, MonitorCommand, PlanProcessorSettings, PowerPlan,
    ProcessorPresetDiagnostics, ProcessorPresetRecommendation, UltimatePerformanceSetupState,
};
use crate::ui::design;
use egui::{self, RichText, Ui};
use std::sync::mpsc;

const SETTINGS_COMBO_WIDTH: f32 = 230.0;
const SETTINGS_VALUE_WIDTH: f32 = 132.0;
const BOOST_MODE_OPTIONS: [(u8, &str); 7] = [
    (0, "Disabled"),
    (1, "Enabled"),
    (2, "Aggressive"),
    (3, "Efficient Enabled"),
    (4, "Efficient Aggressive"),
    (5, "Aggressive at Guaranteed"),
    (6, "Efficient Aggressive at Guaranteed"),
];
const ENERGY_RATE_LINKS: [(&str, &str); 3] = [
    (
        "EnergySage local electricity costs",
        "https://www.energysage.com/local-data/electricity-cost/",
    ),
    (
        "EIA electricity data",
        "https://www.eia.gov/electricity/data.php",
    ),
    (
        "OpenEI Utility Rate Database",
        "https://openei.org/services/doc/rest/util_rates/?version=8",
    ),
];
const CPU_PROFILE_LINKS: [(&str, &str); 3] = [
    (
        "Intel processor specifications",
        "https://www.intel.com/content/www/us/en/products/details/processors.html",
    ),
    (
        "AMD processor specifications",
        "https://www.amd.com/en/products/specifications/processors",
    ),
    (
        "TechPowerUp CPU database",
        "https://www.techpowerup.com/cpu-specs/",
    ),
];

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum SettingsTab {
    Automation,
    Standard,
    Performance,
    LowPower,
    Energy,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ProcessorPresetKind {
    Standard,
    LowPower,
    Performance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TopologySummary {
    kind: CpuTopologyKind,
    processor: String,
    detail: String,
}

fn topology_summary(cpu: Option<&CpuInfo>) -> TopologySummary {
    let Some(cpu) = cpu else {
        return TopologySummary {
            kind: CpuTopologyKind::Unknown,
            processor: "this processor".to_string(),
            detail: "Processor topology is unavailable. Class-specific Windows/OEM settings will be preserved."
                .to_string(),
        };
    };
    let processor = if cpu.brand.trim().is_empty() {
        "this processor".to_string()
    } else {
        cpu.brand.trim().to_string()
    };
    let kind = cpu.topology_kind();
    let detail = match kind {
        CpuTopologyKind::Homogeneous => {
            let count = cpu
                .efficiency_classes
                .first()
                .map(|class| class.logical_processors)
                .or(cpu.logical_processors)
                .unwrap_or_default();
            format!("Single processor class detected ({count} logical processors).")
        }
        CpuTopologyKind::Hybrid => {
            let mut classes = cpu.efficiency_classes.clone();
            classes.sort_by_key(|class| class.value);
            format!(
                "Hybrid processor detected: {} efficient-class and {} faster-class logical processors. This preset configures both classes.",
                classes[0].logical_processors, classes[1].logical_processors
            )
        }
        CpuTopologyKind::Unknown => {
            "Processor topology could not be classified. Class-specific Windows/OEM settings will be preserved."
                .to_string()
        }
    };
    TopologySummary {
        kind,
        processor,
        detail,
    }
}

fn preset_label(
    kind: ProcessorPresetKind,
    recommendation: ProcessorPresetRecommendation,
) -> &'static str {
    match kind {
        ProcessorPresetKind::Standard
            if recommendation.min_percent == 5
                && recommendation.max_percent == 99
                && recommendation.boost_mode == Some(1)
                && recommendation.core_parking_min_cores_percent.is_none() =>
        {
            "Efficiency preset"
        }
        ProcessorPresetKind::Standard
            if recommendation.min_percent == 5
                && recommendation.max_percent == 100
                && recommendation.boost_mode == Some(3)
                && recommendation.core_parking_min_cores_percent.is_none() =>
        {
            "Responsive preset"
        }
        ProcessorPresetKind::Standard => "Custom preset",
        ProcessorPresetKind::LowPower => "Maximum efficiency preset",
        ProcessorPresetKind::Performance => "Maximum responsiveness preset",
    }
}

pub(crate) fn render(
    ui: &mut Ui,
    config: &mut Config,
    tx: &mpsc::Sender<MonitorCommand>,
    state: &AppState,
    automation: &mut Automation,
) {
    let mut changed = false;
    let topology = state
        .cpu_info
        .as_ref()
        .map_or(CpuTopologyKind::Unknown, CpuInfo::topology_kind);

    if let UltimatePerformanceSetupState::Succeeded(plan) = &state.ultimate_performance_setup {
        if config.general.performance_plan_guid != plan.guid {
            config.general.performance_plan_guid.clone_from(&plan.guid);
            changed = true;
        }
    }

    crate::ui::padded_page(ui, |ui| {
        let tab_id = ui.make_persistent_id("settings_tab");
        let mut selected_tab = ui
            .data_mut(|data| data.get_persisted::<SettingsTab>(tab_id))
            .unwrap_or(SettingsTab::Automation);

        settings_tabs(ui, &mut selected_tab);
        ui.data_mut(|data| data.insert_persisted(tab_id, selected_tab));
        ui.add_space(design::spacing::SECTION_GAP);

        egui::ScrollArea::vertical()
            .id_source(("settings_body", selected_tab))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                match selected_tab {
                    SettingsTab::Automation => {
                        render_automation_section(ui, config, automation, &mut changed);
                    }
                    SettingsTab::Standard => {
                        let mut cpu_min_percent = config.general.standard_cpu_min_percent;
                        let mut cpu_max_percent = config.general.standard_cpu_max_percent;
                        let mut boost_mode = config.general.standard_boost_mode;
                        let mut parking = config.general.standard_core_parking_min_cores_percent;
                        let selected_guid = render_plan_tab(
                            ui,
                            state,
                            PlanTab {
                                title: "Standard",
                                description: "Default behavior when no watched app, turbo rescue, or low-power condition is active.",
                                plan_label: "Plan",
                                plan_description: "Used when specialized plan rules are inactive.",
                                combo_id: "standard_plan_combo",
                                guid: config.general.standard_plan_guid.clone(),
                                recommendation: config.general.standard_processor_preset(topology),
                                kind: ProcessorPresetKind::Standard,
                                rationale: "Efficiency prevents turbo while balanced; Responsive permits efficient boost. Both leave core parking under Windows/OEM control.",
                            },
                            &mut changed,
                            |_, _| {},
                            |ui, guid, settings, recommendation, changed| {
                                processor_preset_controls(
                                    ui,
                                    tx,
                                    guid,
                                    settings,
                                    recommendation,
                                    topology,
                                    ProcessorPresetKind::Standard,
                                    &mut cpu_min_percent,
                                    &mut cpu_max_percent,
                                    &mut boost_mode,
                                    &mut parking,
                                    true,
                                    changed,
                                );
                            },
                        );
                        if selected_guid != config.general.standard_plan_guid {
                            config.general.standard_plan_guid = selected_guid;
                            changed = true;
                        }
                        if cpu_min_percent != config.general.standard_cpu_min_percent {
                            config.general.standard_cpu_min_percent = cpu_min_percent;
                            changed = true;
                        }
                        if cpu_max_percent != config.general.standard_cpu_max_percent {
                            config.general.standard_cpu_max_percent = cpu_max_percent;
                            changed = true;
                        }
                        if boost_mode != config.general.standard_boost_mode {
                            config.general.standard_boost_mode = boost_mode;
                            changed = true;
                        }
                        if parking != config.general.standard_core_parking_min_cores_percent {
                            config.general.standard_core_parking_min_cores_percent = parking;
                            changed = true;
                        }
                    }
                    SettingsTab::Performance => {
                        let mut promote_on_battery = config.general.promote_on_battery;
                        let mut turbo_rescue_enabled = config.general.turbo_rescue_enabled;
                        let mut turbo_rescue_cpu_threshold_percent =
                            config.general.turbo_rescue_cpu_threshold_percent;
                        let mut turbo_rescue_window_seconds =
                            config.general.turbo_rescue_window_seconds;
                        let mut performance_cpu_min_percent =
                            config.general.performance_cpu_min_percent;
                        let mut performance_cpu_max_percent =
                            config.general.performance_cpu_max_percent;
                        let mut performance_boost_mode = config.general.performance_boost_mode;
                        let mut performance_core_parking_min_cores_percent =
                            config.general.performance_core_parking_min_cores_percent;
                        let selected_guid = render_performance_plan_tab(
                            ui,
                            state,
                            tx,
                            config.general.performance_plan_guid.clone(),
                            config.general.high_performance_recommendation(topology),
                            topology,
                            &mut performance_cpu_min_percent,
                            &mut performance_cpu_max_percent,
                            &mut performance_boost_mode,
                            &mut performance_core_parking_min_cores_percent,
                            &mut changed,
                            |ui, changed| {
                                design::subsection_heading(ui, "Triggers");
                                ui.add_space(6.0);
                                toggle_cell(
                                    ui,
                                    "Allow High Performance on Battery",
                                    "Battery power will not suppress the High Performance plan.",
                                    &mut promote_on_battery,
                                    changed,
                                );
                                ui.add_space(design::spacing::ROW_GAP);
                                turbo_rescue_controls(
                                    ui,
                                    &mut turbo_rescue_enabled,
                                    &mut turbo_rescue_cpu_threshold_percent,
                                    &mut turbo_rescue_window_seconds,
                                    changed,
                                );
                            },
                        );
                        if selected_guid != config.general.performance_plan_guid {
                            config.general.performance_plan_guid = selected_guid;
                            changed = true;
                        }
                        if promote_on_battery != config.general.promote_on_battery {
                            config.general.promote_on_battery = promote_on_battery;
                            changed = true;
                        }
                        if performance_cpu_min_percent != config.general.performance_cpu_min_percent {
                            config.general.performance_cpu_min_percent = performance_cpu_min_percent;
                            changed = true;
                        }
                        if performance_cpu_max_percent != config.general.performance_cpu_max_percent {
                            config.general.performance_cpu_max_percent = performance_cpu_max_percent;
                            changed = true;
                        }
                        if performance_boost_mode != config.general.performance_boost_mode {
                            config.general.performance_boost_mode = performance_boost_mode;
                            changed = true;
                        }
                        if performance_core_parking_min_cores_percent
                            != config.general.performance_core_parking_min_cores_percent
                        {
                            config.general.performance_core_parking_min_cores_percent =
                                performance_core_parking_min_cores_percent;
                            changed = true;
                        }
                        if turbo_rescue_enabled != config.general.turbo_rescue_enabled {
                            config.general.turbo_rescue_enabled = turbo_rescue_enabled;
                            changed = true;
                        }
                        if turbo_rescue_cpu_threshold_percent
                            != config.general.turbo_rescue_cpu_threshold_percent
                        {
                            config.general.turbo_rescue_cpu_threshold_percent =
                                turbo_rescue_cpu_threshold_percent;
                            changed = true;
                        }
                        if turbo_rescue_window_seconds != config.general.turbo_rescue_window_seconds {
                            config.general.turbo_rescue_window_seconds = turbo_rescue_window_seconds;
                            changed = true;
                        }
                    }
                    SettingsTab::LowPower => {
                        let mut cpu_min_percent = config.general.low_power_cpu_min_percent;
                        let mut cpu_max_percent = config.general.low_power_cpu_max_percent;
                        let mut boost_mode = config.general.low_power_boost_mode;
                        let mut parking = config.general.low_power_core_parking_min_cores_percent;
                        let selected_guid = render_plan_tab(
                            ui,
                            state,
                            PlanTab {
                                title: "Low Power",
                                description: "Idle-state behavior and CPU average conditions required before low power is allowed.",
                                plan_label: "Plan",
                                plan_description: "Used when the machine is idle and CPU activity stays low.",
                                combo_id: "low_power_plan_combo",
                                guid: config.general.low_power_plan_guid.clone(),
                                recommendation: config.general.low_power_processor_preset(topology),
                                kind: ProcessorPresetKind::LowPower,
                                rationale: "The Maximum efficiency preset disables boost, caps processor state, and allows Windows to park idle cores aggressively.",
                            },
                            &mut changed,
                            |ui, changed| {
                                design::subsection_heading(ui, "Triggers");
                                ui.add_space(6.0);
                                settings_grid(ui, |ui, wide| {
                                    let mut cpu_threshold =
                                        config.general.cpu_average_threshold_percent as u64;
                                    numeric_value_cell(
                                        ui,
                                        "CPU Avg Threshold",
                                        "Average CPU usage gate used by low power and turbo rescue.",
                                        &mut cpu_threshold,
                                        1..=100,
                                        "%",
                                        changed,
                                    );
                                    config.general.cpu_average_threshold_percent =
                                        cpu_threshold as u8;
                                    if !wide {
                                        ui.end_row();
                                    }
                                    numeric_value_cell(
                                        ui,
                                        "CPU Avg Window",
                                        "Rolling window used for shared CPU average decisions.",
                                        &mut config.general.cpu_average_window_seconds,
                                        5..=600,
                                        "s",
                                        changed,
                                    );
                                    ui.end_row();
                                    numeric_value_cell(
                                        ui,
                                        "Idle Wait",
                                        "How long the user must be inactive before low power is allowed.",
                                        &mut config.general.idle_wait_seconds,
                                        60..=14_400,
                                        "s",
                                        changed,
                                    );
                                    ui.end_row();
                                });
                            },
                            |ui, guid, settings, recommendation, changed| {
                                processor_preset_controls(
                                    ui,
                                    tx,
                                    guid,
                                    settings,
                                    recommendation,
                                    topology,
                                    ProcessorPresetKind::LowPower,
                                    &mut cpu_min_percent,
                                    &mut cpu_max_percent,
                                    &mut boost_mode,
                                    &mut parking,
                                    true,
                                    changed,
                                );
                            },
                        );
                        if selected_guid != config.general.low_power_plan_guid {
                            config.general.low_power_plan_guid = selected_guid;
                            changed = true;
                        }
                        if cpu_min_percent != config.general.low_power_cpu_min_percent {
                            config.general.low_power_cpu_min_percent = cpu_min_percent;
                            changed = true;
                        }
                        if cpu_max_percent != config.general.low_power_cpu_max_percent {
                            config.general.low_power_cpu_max_percent = cpu_max_percent;
                            changed = true;
                        }
                        if boost_mode != config.general.low_power_boost_mode {
                            config.general.low_power_boost_mode = boost_mode;
                            changed = true;
                        }
                        if parking != config.general.low_power_core_parking_min_cores_percent {
                            config.general.low_power_core_parking_min_cores_percent = parking;
                            changed = true;
                        }
                    }
                    SettingsTab::Energy => render_energy_section(ui, config, &mut changed),
                }
            });
    });

    if changed {
        let _ = crate::config::save(config);
        let _ = tx.send(MonitorCommand::UpdateConfig(config.clone()));
    }
}

fn settings_tabs(ui: &mut Ui, selected: &mut SettingsTab) {
    let tabs = ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.set_min_width(ui.available_width());
        for (tab, label) in settings_tab_labels() {
            let active = *selected == tab;
            let text = if active {
                RichText::new(label).strong()
            } else {
                RichText::new(label)
            };
            let response = ui.add(
                egui::Button::new(text)
                    .fill(egui::Color32::TRANSPARENT)
                    .stroke(egui::Stroke::NONE),
            );
            let visuals = ui.visuals();
            if active {
                ui.painter().line_segment(
                    [response.rect.left_bottom(), response.rect.right_bottom()],
                    egui::Stroke::new(2.0_f32, visuals.selection.stroke.color),
                );
            } else if response.hovered() {
                ui.painter().line_segment(
                    [response.rect.left_bottom(), response.rect.right_bottom()],
                    visuals.widgets.hovered.bg_stroke,
                );
            }
            if response.has_focus() {
                ui.painter().rect_stroke(
                    response.rect.shrink(1.0),
                    design::radius::CONTROL,
                    visuals.widgets.active.bg_stroke,
                );
            }
            if response.clicked() {
                *selected = tab;
            }
        }
    });
    let bottom = tabs.response.rect.bottom() + 2.0;
    ui.painter().hline(
        tabs.response.rect.x_range(),
        bottom,
        ui.visuals().noninteractive().bg_stroke,
    );
}

fn settings_tab_labels() -> [(SettingsTab, &'static str); 5] {
    [
        (SettingsTab::Automation, "Automation"),
        (SettingsTab::Standard, "Standard"),
        (SettingsTab::Performance, "High Performance"),
        (SettingsTab::LowPower, "Low Power"),
        (SettingsTab::Energy, "Energy"),
    ]
}

struct PlanTab {
    title: &'static str,
    description: &'static str,
    plan_label: &'static str,
    plan_description: &'static str,
    combo_id: &'static str,
    guid: String,
    recommendation: ProcessorPresetRecommendation,
    kind: ProcessorPresetKind,
    rationale: &'static str,
}

fn render_plan_tab(
    ui: &mut Ui,
    state: &AppState,
    mut plan: PlanTab,
    changed: &mut bool,
    add_behavior: impl FnOnce(&mut Ui, &mut bool),
    add_processor_recommendation: impl FnOnce(
        &mut Ui,
        &str,
        Option<PlanProcessorSettings>,
        ProcessorPresetRecommendation,
        &mut bool,
    ),
) -> String {
    design::section(ui, plan.title, plan.description, |ui| {
        plan_combo_cell(
            ui,
            plan.plan_label,
            plan.plan_description,
            &state.available_plans,
            &mut plan.guid,
            changed,
            plan.combo_id,
        );

        if plan.kind != ProcessorPresetKind::Standard {
            ui.add_space(design::spacing::SECTION_GAP);
            add_behavior(ui, changed);
        }
        ui.add_space(design::spacing::SECTION_GAP);
        design::subsection_heading(ui, "Processor Limits");
        ui.add_space(6.0);
        processor_recommendation_note(
            ui,
            state.cpu_info.as_ref(),
            preset_label(plan.kind, plan.recommendation),
            plan.rationale,
        );
        ui.add_space(design::spacing::ROW_GAP);
        let settings = state
            .plan_processor_settings
            .get(&plan.guid)
            .and_then(|settings| *settings);
        add_processor_recommendation(ui, &plan.guid, settings, plan.recommendation, changed);
    });
    plan.guid
}

#[allow(clippy::too_many_arguments)]
fn render_performance_plan_tab(
    ui: &mut Ui,
    state: &AppState,
    tx: &mpsc::Sender<MonitorCommand>,
    mut guid: String,
    recommendation: ProcessorPresetRecommendation,
    topology: CpuTopologyKind,
    min_percent: &mut u8,
    max_percent: &mut u8,
    boost_mode: &mut u8,
    core_parking_min_cores_percent: &mut u8,
    changed: &mut bool,
    add_behavior: impl FnOnce(&mut Ui, &mut bool),
) -> String {
    design::section(
        ui,
        "High Performance",
        "Boosted behavior used for watched apps and sustained turbo rescue.",
        |ui| {
            plan_combo_cell(
                ui,
                "Plan",
                "Used when a watched app or turbo rescue is active.",
                &state.available_plans,
                &mut guid,
                changed,
                "performance_plan_combo",
            );

            ultimate_performance_setup_controls(ui, tx, state, recommendation);
            ui.add_space(design::spacing::SECTION_GAP);
            add_behavior(ui, changed);
            ui.add_space(design::spacing::SECTION_GAP);
            design::subsection_heading(ui, "Processor Performance");
            ui.add_space(6.0);
            processor_recommendation_note(
                ui,
                state.cpu_info.as_ref(),
                preset_label(ProcessorPresetKind::Performance, recommendation),
                "The Maximum responsiveness preset keeps processor capacity available, uses aggressive boost, and disables core parking delays.",
            );
            ui.add_space(design::spacing::ROW_GAP);
            let settings = state
                .plan_processor_settings
                .get(&guid)
                .and_then(|settings| *settings);
            let mut parking = Some(*core_parking_min_cores_percent);
            processor_preset_controls(
                ui,
                tx,
                &guid,
                settings,
                recommendation,
                topology,
                ProcessorPresetKind::Performance,
                min_percent,
                max_percent,
                boost_mode,
                &mut parking,
                false,
                changed,
            );
            if let Some(value) = parking {
                *core_parking_min_cores_percent = value;
            }
        },
    );
    guid
}

fn has_ultimate_performance(plans: &[PowerPlan]) -> bool {
    plans
        .iter()
        .any(|plan| plan.name.eq_ignore_ascii_case("Ultimate Performance"))
}

fn processor_recommendation_note(
    ui: &mut Ui,
    cpu: Option<&CpuInfo>,
    preset: &str,
    rationale: &str,
) {
    let summary = topology_summary(cpu);
    design::callout(
        ui,
        Some(&format!("{preset} recommended for {}", summary.processor)),
        design::CalloutTone::Neutral,
        |ui| {
            ui.label(
                RichText::new(summary.detail)
                    .weak()
                    .size(design::type_size::HELP),
            );
            ui.add_space(3.0);
            ui.label(RichText::new(rationale).size(design::type_size::HELP));
        },
    );
}

fn ultimate_performance_setup_controls(
    ui: &mut Ui,
    tx: &mpsc::Sender<MonitorCommand>,
    state: &AppState,
    recommendation: ProcessorPresetRecommendation,
) {
    let missing = !has_ultimate_performance(&state.available_plans);
    let show_result = !matches!(
        state.ultimate_performance_setup,
        UltimatePerformanceSetupState::Idle
    );
    if !missing && !show_result {
        return;
    }

    ui.add_space(design::spacing::ROW_GAP);
    let title = if missing {
        Some("Ultimate Performance is not available")
    } else {
        None
    };
    design::callout(ui, title, design::CalloutTone::Neutral, |ui| {
        if missing {
            ui.label(
                RichText::new(
                    "Ultimate Performance prioritizes responsiveness by reducing power-saving delays. It can use more energy and produce more heat, does not overclock the CPU, and is best used while plugged in.",
                )
                .weak()
                .size(design::type_size::HELP),
            );
            ui.add_space(8.0);
            let pending = matches!(
                state.ultimate_performance_setup,
                UltimatePerformanceSetupState::Pending
            );
            let label = if pending {
                "Adding Ultimate Performance..."
            } else {
                "Add Ultimate Performance"
            };
            if ui.add_enabled(!pending, egui::Button::new(label)).clicked() {
                let _ = tx.send(MonitorCommand::InstallUltimatePerformance { recommendation });
            }
        }

        match &state.ultimate_performance_setup {
            UltimatePerformanceSetupState::Idle => {}
            UltimatePerformanceSetupState::Pending => {
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Windows is adding and configuring the plan.")
                        .weak()
                        .size(design::type_size::HELP),
                );
            }
            UltimatePerformanceSetupState::Succeeded(plan) => {
                if missing {
                    ui.add_space(6.0);
                }
                ui.label(
                    RichText::new(format!("{} was added and selected.", plan.name))
                        .color(design::color::SUCCESS)
                        .size(design::type_size::HELP),
                );
            }
            UltimatePerformanceSetupState::Failed(message) => {
                ui.add_space(6.0);
                ui.label(
                    RichText::new(message)
                        .color(ui.visuals().error_fg_color)
                        .size(design::type_size::HELP),
                );
            }
        }
    });
}

#[allow(clippy::too_many_arguments)]
fn processor_preset_controls(
    ui: &mut Ui,
    tx: &mpsc::Sender<MonitorCommand>,
    guid: &str,
    settings: Option<PlanProcessorSettings>,
    recommendation: ProcessorPresetRecommendation,
    topology: CpuTopologyKind,
    preset_kind: ProcessorPresetKind,
    min_percent: &mut u8,
    max_percent: &mut u8,
    boost_mode: &mut u8,
    core_parking_min_cores_percent: &mut Option<u8>,
    allow_oem_managed_parking: bool,
    changed: &mut bool,
) {
    let diagnostic = ProcessorPresetDiagnostics::for_settings(settings.as_ref(), recommendation);
    settings_grid(ui, |ui, wide| {
        preset_recommendation_controls(
            ui,
            recommendation,
            topology,
            preset_kind,
            min_percent,
            max_percent,
            boost_mode,
            core_parking_min_cores_percent,
            changed,
        );
        if !wide {
            ui.end_row();
        }
        preset_current_configuration(ui, tx, guid, settings, recommendation, diagnostic, topology);
        ui.end_row();
    });
    ui.add_space(design::spacing::ROW_GAP);
    egui::CollapsingHeader::new("Advanced overrides")
        .id_source(("processor_preset_advanced", preset_kind as u8))
        .show(ui, |ui| {
            let mut min = *min_percent as u64;
            numeric_value_cell(
                ui,
                "Min Processor State",
                "Minimum processor state for plugged-in and battery power.",
                &mut min,
                0..=100,
                "%",
                changed,
            );
            ui.add_space(design::spacing::ROW_GAP);
            let mut max = *max_percent as u64;
            numeric_value_cell(
                ui,
                "Max Processor State",
                "Maximum processor state for plugged-in and battery power.",
                &mut max,
                0..=100,
                "%",
                changed,
            );
            *min_percent = min.min(max) as u8;
            *max_percent = max.max(min) as u8;

            ui.add_space(design::spacing::ROW_GAP);
            boost_mode_cell(ui, boost_mode, changed);
            ui.add_space(design::spacing::ROW_GAP);
            parking_override_cell(
                ui,
                core_parking_min_cores_percent,
                allow_oem_managed_parking,
                changed,
            );
        });
}

#[allow(clippy::too_many_arguments)]
fn preset_recommendation_controls(
    ui: &mut Ui,
    recommendation: ProcessorPresetRecommendation,
    topology: CpuTopologyKind,
    preset_kind: ProcessorPresetKind,
    min_percent: &mut u8,
    max_percent: &mut u8,
    boost_mode: &mut u8,
    core_parking_min_cores_percent: &mut Option<u8>,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        ui.label(
            RichText::new(preset_label(preset_kind, recommendation))
                .size(design::type_size::LABEL)
                .strong(),
        );
        ui.add_space(3.0);
        let parking = recommendation.core_parking_min_cores_percent.map_or_else(
            || "Windows/OEM managed".to_string(),
            |value| format!("{value}% minimum"),
        );
        ui.label(
            RichText::new(format!(
                "{}% min, {}% max, {} boost, {parking} core parking{}.",
                recommendation.min_percent,
                recommendation.max_percent,
                recommendation
                    .boost_mode
                    .map_or("Windows/OEM managed", |value| boost_mode_name(value as u8)),
                if topology == CpuTopologyKind::Hybrid {
                    ", mirrored across both processor classes"
                } else {
                    ""
                }
            ))
            .weak()
            .size(design::type_size::HELP),
        );

        if preset_kind == ProcessorPresetKind::Standard {
            ui.add_space(8.0);
            let efficiency = *min_percent == 5
                && *max_percent == 99
                && *boost_mode == 0
                && core_parking_min_cores_percent.is_none();
            let label = if efficiency {
                "Use Responsive preset"
            } else {
                "Use Efficiency preset"
            };
            if ui.button(label).clicked() {
                *min_percent = 5;
                *max_percent = if efficiency { 100 } else { 99 };
                *boost_mode = if efficiency { 3 } else { 0 };
                *core_parking_min_cores_percent = None;
                *changed = true;
            }
        }
    });
}

fn boost_mode_cell(ui: &mut Ui, boost_mode: &mut u8, changed: &mut bool) {
    ui.vertical(|ui| {
        design::setting_label(
            ui,
            "Processor Boost Mode",
            "Controls how aggressively Windows requests CPU boost frequencies.",
        );
        ui.add_space(6.0);
        let control_width = ui.available_width().min(SETTINGS_COMBO_WIDTH);
        egui::ComboBox::from_id_source("processor_boost_mode_combo")
            .selected_text(boost_mode_name(*boost_mode))
            .width(control_width)
            .wrap()
            .show_ui(ui, |ui| {
                for (value, label) in BOOST_MODE_OPTIONS {
                    if ui.selectable_value(boost_mode, value, label).changed() {
                        *changed = true;
                    }
                }
            });
    });
}

fn parking_override_cell(
    ui: &mut Ui,
    parking: &mut Option<u8>,
    allow_oem_managed: bool,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        design::setting_label(
            ui,
            "Core Parking Minimum",
            "Minimum percentage of logical cores Windows keeps available.",
        );
        if allow_oem_managed {
            let mut managed = parking.is_none();
            if ui
                .checkbox(&mut managed, "Let Windows/OEM manage this setting")
                .changed()
            {
                *parking = if managed { None } else { Some(0) };
                *changed = true;
            }
        }
        if let Some(value) = parking {
            let mut numeric = u64::from(*value);
            let width = ui.available_width().min(SETTINGS_VALUE_WIDTH);
            if ui
                .add_sized(
                    [width, design::spacing::CONTROL_HEIGHT],
                    egui::DragValue::new(&mut numeric)
                        .range(0..=100)
                        .suffix(" %"),
                )
                .changed()
            {
                *value = numeric as u8;
                *changed = true;
            }
        }
    });
}

fn preset_current_configuration(
    ui: &mut Ui,
    tx: &mpsc::Sender<MonitorCommand>,
    guid: &str,
    settings: Option<PlanProcessorSettings>,
    recommendation: ProcessorPresetRecommendation,
    diagnostic: ProcessorPresetDiagnostics,
    topology: CpuTopologyKind,
) {
    ui.vertical(|ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new("Current Configuration")
                    .size(design::type_size::LABEL)
                    .strong(),
            );
            let (label, kind) = match diagnostic {
                ProcessorPresetDiagnostics::Configured => {
                    ("Configured", design::StatusKind::Success)
                }
                ProcessorPresetDiagnostics::NeedsReview => {
                    ("Not Configured", design::StatusKind::Warning)
                }
                ProcessorPresetDiagnostics::Unavailable => {
                    ("Unavailable", design::StatusKind::Muted)
                }
            };
            design::compact_status_badge(ui, label, kind);
        });
        ui.add_space(2.0);
        ui.label(
            RichText::new(
                "Processor state, boost behavior, and core parking for plugged-in and battery power.",
            )
            .weak()
            .size(design::type_size::HELP),
        );
        ui.add_space(6.0);
        if let Some(settings) = settings {
            let column_width = ((ui.available_width() - 28.0) / 3.0).max(1.0);
            egui::Grid::new(ui.next_auto_id())
                .num_columns(3)
                .spacing([14.0, 6.0])
                .max_col_width(column_width)
                .show(ui, |ui| {
                    ui.label("");
                    ui.label(
                        RichText::new("Plugged in")
                            .weak()
                            .size(design::type_size::HELP),
                    );
                    ui.label(
                        RichText::new("On battery")
                            .weak()
                            .size(design::type_size::HELP),
                    );
                    ui.end_row();

                    ui.label("Min");
                    ui.label(RichText::new(format_limit(settings.min_percent.ac)).monospace());
                    ui.label(RichText::new(format_limit(settings.min_percent.dc)).monospace());
                    ui.end_row();

                    ui.label("Max");
                    ui.label(RichText::new(format_limit(settings.max_percent.ac)).monospace());
                    ui.label(RichText::new(format_limit(settings.max_percent.dc)).monospace());
                    ui.end_row();

                    ui.label("Boost");
                    ui.label(RichText::new(format_boost_mode(settings.boost_mode.ac)).monospace());
                    ui.label(RichText::new(format_boost_mode(settings.boost_mode.dc)).monospace());
                    ui.end_row();

                    ui.label("Core parking min");
                    ui.label(RichText::new(format_limit(settings.core_parking_min_cores_percent.ac)).monospace());
                    ui.label(RichText::new(format_limit(settings.core_parking_min_cores_percent.dc)).monospace());
                    ui.end_row();

                    if topology == CpuTopologyKind::Hybrid {
                        ui.label("Faster class min");
                        ui.label(RichText::new(format_limit(settings.class1_min_percent.ac)).monospace());
                        ui.label(RichText::new(format_limit(settings.class1_min_percent.dc)).monospace());
                        ui.end_row();

                        ui.label("Faster class max");
                        ui.label(RichText::new(format_limit(settings.class1_max_percent.ac)).monospace());
                        ui.label(RichText::new(format_limit(settings.class1_max_percent.dc)).monospace());
                        ui.end_row();

                        ui.label("Faster class parking min");
                        ui.label(RichText::new(format_limit(
                            settings.class1_core_parking_min_cores_percent.ac,
                        )).monospace());
                        ui.label(RichText::new(format_limit(
                            settings.class1_core_parking_min_cores_percent.dc,
                        )).monospace());
                        ui.end_row();
                    }
                });
        } else {
            ui.label(
                RichText::new("Windows did not return performance settings for this plan.")
                    .weak()
                    .size(design::type_size::HELP),
            );
        }
        if diagnostic != ProcessorPresetDiagnostics::Configured
            && ui.button("Apply recommended processor preset").clicked()
        {
            let _ = tx.send(MonitorCommand::ApplyProcessorPreset {
                guid: guid.to_string(),
                recommendation,
            });
        }
    });
}

fn boost_mode_name(value: u8) -> &'static str {
    BOOST_MODE_OPTIONS
        .iter()
        .find_map(|(option, label)| (*option == value).then_some(*label))
        .unwrap_or("Unknown")
}

fn format_boost_mode(value: Option<u32>) -> String {
    value.map_or_else(
        || "n/a".to_string(),
        |value| boost_mode_name(value as u8).to_string(),
    )
}

fn turbo_rescue_controls(
    ui: &mut Ui,
    enabled: &mut bool,
    threshold_percent: &mut u8,
    window_seconds: &mut u64,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        design::setting_label(
            ui,
            "Turbo Rescue",
            "Promotes to High Performance when CPU speed stays above base clock.",
        );
        ui.add_space(6.0);
        settings_grid(ui, |ui, wide| {
            toggle_cell(
                ui,
                "Enabled",
                "Allow above-base CPU speed to promote High Performance.",
                enabled,
                changed,
            );
            if !wide {
                ui.end_row();
            }
            let mut threshold = *threshold_percent as u64;
            numeric_value_cell(
                ui,
                "CPU Avg Threshold",
                "Minimum rolling CPU average needed for Turbo Rescue.",
                &mut threshold,
                1..=100,
                "%",
                changed,
            );
            *threshold_percent = threshold as u8;
            ui.end_row();
            numeric_value_cell(
                ui,
                "Sustain Window",
                "Time CPU speed must stay above base before switching.",
                window_seconds,
                3..=120,
                "s",
                changed,
            );
            ui.end_row();
        });
    });
}

fn format_limit(value: Option<u32>) -> String {
    value.map_or_else(|| "n/a".to_string(), |value| format!("{value}%"))
}

fn render_automation_section(
    ui: &mut Ui,
    config: &mut Config,
    automation: &mut Automation,
    changed: &mut bool,
) {
    design::section(
        ui,
        "Startup",
        "Use Windows Task Scheduler to start PowerPlanner when you sign in.",
        |ui| {
            let (status, tone) = match (&automation.status, automation.pending, &automation.error) {
                (_, true, _) => ("Working…", design::StatusKind::Muted),
                (_, false, Some(_)) => ("Task Scheduler error", design::StatusKind::Warning),
                (Some(Status::Ready), false, None) => ("Registered", design::StatusKind::Success),
                (Some(Status::NeedsRepair(_)), false, None) => {
                    ("Needs repair", design::StatusKind::Warning)
                }
                (Some(Status::Missing), false, None) => {
                    ("Not registered", design::StatusKind::Muted)
                }
                (None, false, None) => ("Not checked", design::StatusKind::Muted),
            };
            design::status_badge(ui, status, tone);
            if let Some(error) = &automation.error {
                ui.label(RichText::new(error).color(ui.visuals().error_fg_color));
            }
            if let Some(Status::NeedsRepair(reason)) = &automation.status {
                ui.label(
                    RichText::new(reason)
                        .color(design::muted_text(ui.visuals()))
                        .size(design::type_size::HELP),
                );
            }
            ui.add_space(design::spacing::ROW_GAP);
            let mut action = None;
            ui.add_enabled_ui(!automation.pending, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let enable_label = match &automation.status {
                        Some(Status::Missing) => Some("Register"),
                        Some(Status::NeedsRepair(_)) => Some("Repair"),
                        _ => None,
                    };
                    if let Some(label) = enable_label {
                        if design::command_button(ui, label).clicked() {
                            action = Some(Action::Enable);
                        }
                    }
                    if matches!(
                        automation.status,
                        Some(Status::Ready | Status::NeedsRepair(_))
                    ) && design::command_button(ui, "Remove").clicked()
                    {
                        action = Some(Action::Remove);
                    }
                    if design::command_button(ui, "Refresh").clicked() {
                        action = Some(Action::Check);
                    }
                });
            });
            if let Some(action) = action {
                automation.start(action, ui.ctx());
            }
        },
    );

    ui.add_space(design::spacing::SECTION_GAP);
    design::section(
        ui,
        "Failure Recovery",
        "Scheduled monitoring retries an unexpected exit up to three times, one minute apart. It does not retry an intentional exit or a manual launch.",
        |ui| {
            design::setting_label(
                ui,
                "Last recovery",
                automation.last_recovery.as_deref().unwrap_or("No recovery recorded."),
            );
        },
    );

    ui.add_space(design::spacing::SECTION_GAP);
    design::section(
        ui,
        "Monitoring Timing",
        "These settings apply across power plans.",
        |ui| {
            settings_grid(ui, |ui, wide| {
                numeric_value_cell(
                    ui,
                    "Poll Interval",
                    "Monitor cadence for scans and rules. Hidden windows poll less often.",
                    &mut config.general.poll_interval_ms,
                    1_000..=5_000,
                    "ms",
                    changed,
                );
                if !wide {
                    ui.end_row();
                }
                numeric_value_cell(
                    ui,
                    "High Performance Hold",
                    "Time to stay in High Performance after a boost trigger clears.",
                    &mut config.general.hold_performance_seconds,
                    0..=300,
                    "s",
                    changed,
                );
                ui.end_row();
            });
        },
    );
}

fn render_energy_section(ui: &mut Ui, config: &mut Config, changed: &mut bool) {
    design::section(
        ui,
        "Energy Estimates",
        "Configure estimated CPU power and estimated cost calculations.",
        |ui| {
            settings_grid(ui, |ui, wide| {
                float_value_cell(
                    ui,
                    "Electricity Rate",
                    "Manual electricity price used for estimated CPU cost.",
                    &mut config.general.energy_rate_dollars_per_kwh,
                    FloatFieldSpec {
                        range: 0.0..=2.0,
                        suffix: " $/kWh",
                        speed: 0.001,
                    },
                    changed,
                );
                if !wide {
                    ui.end_row();
                }
                text_value_cell(
                    ui,
                    "Rate Source",
                    "Short label shown for the manual electricity rate.",
                    &mut config.general.energy_rate_source_label,
                    changed,
                );
                ui.end_row();

                toggle_cell(
                    ui,
                    "Estimated CPU Power",
                    "Show modeled CPU watts, cost, and savings on the dashboard.",
                    &mut config.general.energy_estimates_enabled,
                    changed,
                );
                if !wide {
                    ui.end_row();
                }
                text_value_cell(
                    ui,
                    "CPU Profile Source",
                    "Short label shown for the modeled CPU power profile.",
                    &mut config.general.cpu_power_source_label,
                    changed,
                );
                ui.end_row();
            });

            ui.add_space(design::spacing::SECTION_GAP);
            design::subsection_heading(ui, "CPU Watt Profile");
            ui.add_space(6.0);
            settings_grid(ui, |ui, wide| {
                float_value_cell(
                    ui,
                    "Idle Watts",
                    "Estimated CPU package watts when usage is quiet.",
                    &mut config.general.cpu_idle_watts,
                    FloatFieldSpec {
                        range: 0.0..=500.0,
                        suffix: " W",
                        speed: 0.5,
                    },
                    changed,
                );
                if !wide {
                    ui.end_row();
                }
                float_value_cell(
                    ui,
                    "Base Watts",
                    "Estimated CPU package watts near base frequency under load.",
                    &mut config.general.cpu_base_watts,
                    FloatFieldSpec {
                        range: 0.0..=500.0,
                        suffix: " W",
                        speed: 1.0,
                    },
                    changed,
                );
                ui.end_row();

                float_value_cell(
                    ui,
                    "Turbo Watts",
                    "Estimated CPU package watts when running above base frequency.",
                    &mut config.general.cpu_turbo_watts,
                    FloatFieldSpec {
                        range: 0.0..=500.0,
                        suffix: " W",
                        speed: 1.0,
                    },
                    changed,
                );
                ui.end_row();
            });

            if config.general.cpu_base_watts < config.general.cpu_idle_watts {
                config.general.cpu_base_watts = config.general.cpu_idle_watts;
                *changed = true;
            }
            if config.general.cpu_turbo_watts < config.general.cpu_base_watts {
                config.general.cpu_turbo_watts = config.general.cpu_base_watts;
                *changed = true;
            }

            ui.add_space(design::spacing::SECTION_GAP);
            render_energy_reference_links(ui);
        },
    );
}

fn render_energy_reference_links(ui: &mut Ui) {
    design::callout(
        ui,
        Some("Reference data"),
        design::CalloutTone::Neutral,
        |ui| {
            ui.label(
                RichText::new("PowerPlanner uses manual estimates in v1. These sources can help set your electricity rate and CPU watt profile.")
                    .weak()
                    .size(design::type_size::HELP),
            );
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Energy rates:").strong());
                for (label, url) in ENERGY_RATE_LINKS {
                    ui.hyperlink_to(label, url);
                }
            });
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("CPU watt profile:").strong());
                for (label, url) in CPU_PROFILE_LINKS {
                    ui.hyperlink_to(label, url);
                }
            });
        },
    );
}

fn settings_grid(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui, bool)) {
    let gap = 18.0;
    let width = ui.available_width();
    let wide = width >= 560.0;
    let columns = if wide { 2 } else { 1 };
    let column_width = if wide { (width - gap) / 2.0 } else { width };
    egui::Grid::new(ui.next_auto_id().with(columns))
        .num_columns(columns)
        .spacing([gap, design::spacing::ROW_GAP])
        .min_col_width(column_width)
        .max_col_width(column_width)
        .show(ui, |ui| add_contents(ui, wide));
}

fn plan_combo_cell(
    ui: &mut Ui,
    label: &str,
    description: &str,
    available_plans: &[PowerPlan],
    selected_guid: &mut String,
    changed: &mut bool,
    combo_id: &str,
) {
    let current = available_plans
        .iter()
        .find(|p| p.guid == *selected_guid)
        .map_or("Select a plan", |p| p.name.as_str());

    ui.vertical(|ui| {
        design::setting_label(ui, label, description);
        ui.add_space(6.0);
        let control_width = ui.available_width().min(SETTINGS_COMBO_WIDTH);
        egui::ComboBox::from_id_source(combo_id)
            .selected_text(current)
            .width(control_width)
            .wrap()
            .show_ui(ui, |ui| {
                for plan in available_plans {
                    if ui
                        .selectable_label(*selected_guid == plan.guid, &plan.name)
                        .clicked()
                    {
                        selected_guid.clone_from(&plan.guid);
                        *changed = true;
                    }
                }
            });
    });
}

fn field_header(ui: &mut Ui, label: &str, description: &str) {
    ui.vertical(|ui| {
        ui.set_min_height(design::type_size::LABEL + 2.0 * design::type_size::HELP + 4.0);
        design::setting_label(ui, label, description);
    });
    ui.add_space(6.0);
}

fn numeric_value_cell(
    ui: &mut Ui,
    label: &str,
    description: &str,
    value: &mut u64,
    range: std::ops::RangeInclusive<u64>,
    suffix: &str,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        field_header(ui, label, description);
        let numeric = egui::DragValue::new(value)
            .range(range)
            .suffix(format!(" {suffix}"))
            .speed(1.0);
        let control_width = ui.available_width().min(SETTINGS_VALUE_WIDTH);
        if ui
            .add_sized([control_width, design::spacing::CONTROL_HEIGHT], numeric)
            .changed()
        {
            *changed = true;
        }
    });
}

struct FloatFieldSpec<'a> {
    range: std::ops::RangeInclusive<f64>,
    suffix: &'a str,
    speed: f64,
}

fn float_value_cell(
    ui: &mut Ui,
    label: &str,
    description: &str,
    value: &mut f64,
    spec: FloatFieldSpec,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        field_header(ui, label, description);
        let numeric = egui::DragValue::new(value)
            .range(spec.range)
            .suffix(spec.suffix)
            .speed(spec.speed);
        let control_width = ui.available_width().min(SETTINGS_VALUE_WIDTH);
        if ui
            .add_sized([control_width, design::spacing::CONTROL_HEIGHT], numeric)
            .changed()
        {
            *changed = true;
        }
    });
}

fn text_value_cell(
    ui: &mut Ui,
    label: &str,
    description: &str,
    value: &mut String,
    changed: &mut bool,
) {
    ui.vertical(|ui| {
        field_header(ui, label, description);
        let control_width = ui.available_width().min(SETTINGS_COMBO_WIDTH);
        if ui
            .add_sized(
                [control_width, design::spacing::CONTROL_HEIGHT],
                egui::TextEdit::singleline(value),
            )
            .changed()
        {
            *changed = true;
        }
    });
}

fn toggle_cell(ui: &mut Ui, label: &str, description: &str, value: &mut bool, changed: &mut bool) {
    ui.vertical(|ui| {
        field_header(ui, label, description);
        if design::enabled_badge_button(ui, *value).clicked() {
            *value = !*value;
            *changed = true;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_tabs_include_energy_estimates() {
        let labels = settings_tab_labels();

        assert_eq!(labels.len(), 5);
        assert!(labels
            .iter()
            .any(|(tab, label)| *tab == SettingsTab::Energy && *label == "Energy"));
    }

    #[test]
    fn energy_settings_exposes_reference_links() {
        assert_eq!(ENERGY_RATE_LINKS.len(), 3);
        assert_eq!(CPU_PROFILE_LINKS.len(), 3);
        assert!(ENERGY_RATE_LINKS
            .iter()
            .any(|(label, _)| label.contains("EIA")));
        assert!(CPU_PROFILE_LINKS
            .iter()
            .any(|(label, _)| label.contains("Intel")));
    }

    #[test]
    fn boost_mode_options_cover_all_windows_values() {
        assert_eq!(BOOST_MODE_OPTIONS.len(), 7);
        assert_eq!(boost_mode_name(0), "Disabled");
        assert_eq!(boost_mode_name(2), "Aggressive");
        assert_eq!(boost_mode_name(6), "Efficient Aggressive at Guaranteed");
        assert_eq!(boost_mode_name(7), "Unknown");
    }

    #[test]
    fn ultimate_performance_detection_is_exact_and_case_insensitive() {
        let plans = vec![
            PowerPlan {
                guid: "high".into(),
                name: "High Performance".into(),
            },
            PowerPlan {
                guid: "ultimate".into(),
                name: "ultimate performance".into(),
            },
        ];

        assert!(has_ultimate_performance(&plans));
        assert!(!has_ultimate_performance(&plans[..1]));
    }

    #[test]
    fn topology_summary_copies_hybrid_class_counts() {
        let cpu = CpuInfo {
            brand: "Example Hybrid CPU".into(),
            logical_processors: Some(12),
            efficiency_classes: vec![
                crate::types::CpuEfficiencyClass {
                    value: 8,
                    logical_processors: 4,
                },
                crate::types::CpuEfficiencyClass {
                    value: 0,
                    logical_processors: 8,
                },
            ],
            ..CpuInfo::default()
        };

        let summary = topology_summary(Some(&cpu));

        assert_eq!(summary.kind, CpuTopologyKind::Hybrid);
        assert_eq!(summary.processor, "Example Hybrid CPU");
        assert!(summary.detail.contains("8 efficient-class"));
        assert!(summary.detail.contains("4 faster-class"));
    }

    #[test]
    fn standard_preset_labels_distinguish_efficiency_and_responsive() {
        let mut config = Config::default();
        let efficiency = config
            .general
            .standard_processor_preset(CpuTopologyKind::Homogeneous);
        assert_eq!(
            preset_label(ProcessorPresetKind::Standard, efficiency),
            "Efficiency preset"
        );

        config.general.standard_cpu_max_percent = 100;
        config.general.standard_boost_mode = 3;
        let responsive = config
            .general
            .standard_processor_preset(CpuTopologyKind::Homogeneous);
        assert_eq!(
            preset_label(ProcessorPresetKind::Standard, responsive),
            "Responsive preset"
        );
    }
}
