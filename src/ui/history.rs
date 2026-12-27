use crate::types::{AppState, PowerEvent};
use crate::ui::design;
#[cfg(test)]
use chrono::Local;
use egui::RichText;
use egui_extras::{Column, TableBuilder};

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum PowerSourceFilter {
    #[default]
    All,
    Ac,
    Battery,
}

impl PowerSourceFilter {
    fn matches(self, event: &PowerEvent) -> bool {
        match self {
            Self::All => true,
            Self::Ac => !event.on_battery,
            Self::Battery => event.on_battery,
        }
    }
}

pub(crate) fn render(ui: &mut egui::Ui, state: &AppState) {
    crate::ui::padded_page(ui, |ui| {
        design::section_with_header_action(
            ui,
            "Recent Events",
            "Review plan changes, triggers, and power source context.",
            |ui| {
                if design::command_button(ui, "Open Log").clicked() {
                    open_log();
                }
                if design::command_button(ui, "Export CSV").clicked() {
                    export_to_desktop();
                }
            },
            |ui| {
                render_event_table(ui, state);
            },
        );
    });
}

fn render_event_table(ui: &mut egui::Ui, state: &AppState) {
    if state.recent_events.is_empty() {
        ui.label(
            RichText::new("No recent plan events yet.")
                .weak()
                .size(design::type_size::LABEL),
        );
        return;
    }

    let search_id = egui::Id::new("history_search");
    let filter_id = egui::Id::new("history_power_source_filter");
    let mut search = ui.data(|data| data.get_temp::<String>(search_id).unwrap_or_default());
    let mut power_filter = ui
        .data(|data| data.get_temp::<PowerSourceFilter>(filter_id))
        .unwrap_or_default();

    let previous_filter = power_filter;
    let search_changed = ui
        .horizontal_wrapped(|ui| {
            let changed = ui
                .horizontal(|ui| {
                    let label = ui.label("Search");
                    ui.add_sized(
                        [240.0, design::spacing::CONTROL_HEIGHT],
                        egui::TextEdit::singleline(&mut search)
                            .hint_text("Plan, trigger, or power source")
                            .margin(egui::vec2(8.0, 5.0)),
                    )
                    .labelled_by(label.id)
                    .changed()
                })
                .inner;
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let label = ui.label("Power source");
                egui::ComboBox::from_id_source(filter_id)
                    .width(100.0)
                    .selected_text(match power_filter {
                        PowerSourceFilter::All => "All",
                        PowerSourceFilter::Ac => "AC",
                        PowerSourceFilter::Battery => "Battery",
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut power_filter, PowerSourceFilter::All, "All");
                        ui.selectable_value(&mut power_filter, PowerSourceFilter::Ac, "AC");
                        ui.selectable_value(
                            &mut power_filter,
                            PowerSourceFilter::Battery,
                            "Battery",
                        );
                    })
                    .response
                    .labelled_by(label.id);
            });
            changed
        })
        .inner;
    ui.add_space(6.0);
    let query = search.trim().to_lowercase();
    ui.data_mut(|data| {
        data.insert_temp(search_id, search);
        data.insert_temp(filter_id, power_filter);
    });
    let events: Vec<_> = state
        .recent_events
        .iter()
        .filter(|event| power_filter.matches(event) && event_matches_search(event, &query))
        .collect();
    ui.label(
        RichText::new(format!(
            "{} of {} events",
            events.len(),
            state.recent_events.len()
        ))
        .weak()
        .size(design::type_size::HELP),
    );
    if events.is_empty() {
        ui.label("No events match these filters.");
        return;
    }

    let table_height = (ui.available_height() - 32.0).max(0.0);
    let mut table = TableBuilder::new(ui)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .max_scroll_height(table_height)
        .column(Column::initial(159.0).at_least(150.0).clip(true))
        .column(Column::initial(150.0).at_least(112.0).clip(true))
        .column(Column::remainder().clip(true))
        .column(Column::exact(112.0).clip(true));
    if search_changed || previous_filter != power_filter {
        table = table.vertical_scroll_offset(0.0);
    }
    table
        .header(28.0, |mut header| {
            header.col(|ui| {
                ui.strong("Time");
            });
            header.col(|ui| {
                ui.strong("Plan");
            });
            header.col(|ui| {
                ui.strong("Trigger");
            });
            header.col(|ui| {
                ui.strong("Power source");
            });
        })
        .body(|body| {
            body.rows(32.0_f32, events.len(), |mut row| {
                let event = events[row.index()];
                row.col(|ui| {
                    ui.label(event.ts.format("%Y-%m-%d %H:%M:%S").to_string());
                });
                row.col(|ui| {
                    ui.add(egui::Label::new(&event.plan_name).truncate())
                        .on_hover_text(&event.plan_name);
                });
                row.col(|ui| {
                    let label = trigger_label(&event.trigger);
                    ui.add(egui::Label::new(label).truncate())
                        .on_hover_text(&event.trigger);
                });
                row.col(|ui| {
                    ui.label(power_label(event.on_battery, event.battery_pct));
                });
            });
        });
}

fn event_matches_search(event: &PowerEvent, search: &str) -> bool {
    search.is_empty()
        || event.plan_name.to_lowercase().contains(search)
        || event.trigger.to_lowercase().contains(search)
        || trigger_label(&event.trigger)
            .to_lowercase()
            .contains(search)
        || power_label(event.on_battery, event.battery_pct)
            .to_lowercase()
            .contains(search)
}

fn trigger_label(trigger: &str) -> String {
    match trigger.trim().to_lowercase().as_str() {
        "" => "Unknown trigger".to_string(),
        "input resumed" => "Input resumed".to_string(),
        "cpu above threshold" => "CPU rose above threshold".to_string(),
        "entered low power" => "Idle and CPU quiet".to_string(),
        "startup" => "Startup".to_string(),
        "hold expired" => "Hold timer expired".to_string(),
        "manual" => "Manual override".to_string(),
        _ if trigger.trim().to_lowercase().ends_with(".exe") => trigger.trim().to_owned(),
        _ => capitalize_first(trigger.trim()),
    }
}

fn capitalize_first(text: &str) -> String {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    first.to_uppercase().chain(chars).collect()
}

fn power_label(on_battery: bool, battery_pct: Option<u8>) -> String {
    if on_battery {
        battery_pct.map_or_else(|| "Battery".to_string(), |p| format!("Battery {p}%"))
    } else {
        "AC".to_string()
    }
}

fn export_to_desktop() {
    if let Ok(conn) = crate::db::open() {
        if let Ok(csv) = crate::db::export_csv(&conn) {
            let path = dirs::desktop_dir()
                .unwrap_or_else(|| std::path::PathBuf::from("."))
                .join("powerplanner_history.csv");
            if std::fs::write(&path, csv).is_ok() {
                let _ = spawn_no_window("explorer", &[path.to_string_lossy().as_ref()]);
            }
        }
    }
}

fn open_log() {
    let log_path = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("PowerPlanner")
        .join("powerplanner.log");
    let _ = spawn_no_window("notepad", &[log_path.to_string_lossy().as_ref()]);
}

fn spawn_no_window(prog: &str, args: &[&str]) -> std::io::Result<std::process::Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new(prog)
            .args(args)
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    }
    #[cfg(not(windows))]
    {
        std::process::Command::new(prog).args(args).spawn()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(
        plan_name: &str,
        trigger: &str,
        on_battery: bool,
        battery_pct: Option<u8>,
    ) -> PowerEvent {
        PowerEvent {
            ts: Local::now(),
            plan_name: plan_name.to_string(),
            plan_guid: String::new(),
            trigger: trigger.to_string(),
            on_battery,
            battery_pct,
        }
    }

    #[test]
    fn trigger_label_turns_raw_reasons_into_user_copy() {
        assert_eq!(trigger_label("rustc.exe"), "rustc.exe");
        assert_eq!(trigger_label("input resumed"), "Input resumed");
        assert_eq!(
            trigger_label("cpu above threshold"),
            "CPU rose above threshold"
        );
        assert_eq!(trigger_label("entered low power"), "Idle and CPU quiet");
        assert_eq!(trigger_label("startup"), "Startup");
    }

    #[test]
    fn search_matches_plan_trigger_and_power_source_case_insensitively() {
        let event = event("Balanced", "Rustc.exe", true, Some(63));
        assert!(event_matches_search(&event, &"BALANCED".to_lowercase()));
        assert!(event_matches_search(&event, "rustc"));
        assert!(event_matches_search(&event, "battery 63%"));
        assert!(event_matches_search(&event, ""));
        assert!(!event_matches_search(&event, "missing"));
        let hold = self::event("Balanced", "hold expired", false, None);
        assert!(event_matches_search(&hold, "timer"));
    }

    #[test]
    fn power_source_filter_matches_ac_battery_and_missing_percent() {
        let ac = event("Balanced", "manual", false, None);
        let battery = event("Balanced", "manual", true, None);
        assert!(PowerSourceFilter::Ac.matches(&ac));
        assert!(!PowerSourceFilter::Ac.matches(&battery));
        assert!(PowerSourceFilter::Battery.matches(&battery));
        assert!(!PowerSourceFilter::Battery.matches(&ac));
        assert!(event_matches_search(&battery, "battery"));
    }

    #[test]
    fn power_label_includes_battery_percent_when_available() {
        assert_eq!(power_label(true, Some(63)), "Battery 63%");
        assert_eq!(power_label(true, None), "Battery");
        assert_eq!(power_label(false, Some(63)), "AC");
    }
}
