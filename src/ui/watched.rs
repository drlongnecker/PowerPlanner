use crate::config::Config;
use crate::types::{AppState, MonitorCommand, RunningProcess};
use crate::ui::design;
use crate::watch::WatchRules;
use egui::Ui;
use egui_extras::{Column, TableBuilder};
use std::sync::{mpsc, Arc};

const ACTION_COLUMN_WIDTH: f32 = 38.0;
const MIN_SPLIT_WIDTH: f32 = 640.0;
const WATCH_ROW_HEIGHT: f32 = 32.0;

#[derive(Default)]
pub(crate) struct Picker {
    source: Option<(Arc<Vec<RunningProcess>>, Arc<WatchRules>)>,
    rows: Vec<usize>,
    has_unwatched: bool,
}

impl Picker {
    pub(crate) fn render(
        &mut self,
        ui: &mut Ui,
        state: &AppState,
        tx: &mpsc::Sender<MonitorCommand>,
        config: &mut Config,
    ) {
        crate::ui::padded_page(ui, |ui| {
            let error_id = ui.make_persistent_id("watch_rule_error");
            design::section(
                ui,
                "Watched Apps",
                "Processes here trigger High Performance mode when running.",
                |ui| {
                    let id = ui.make_persistent_id("add_proc_input");
                    let mut text = ui
                        .data_mut(|d| d.remove_temp::<String>(id))
                        .unwrap_or_default();
                    let search_changed = ui
                        .horizontal_top(|ui| {
                            let input_width = (ui.available_width() - 188.0).max(180.0);
                            let resp = ui.add_sized(
                                [input_width, design::spacing::CONTROL_HEIGHT],
                                egui::TextEdit::singleline(&mut text)
                                    .hint_text("Filter running apps or enter a watch rule")
                                    .margin(egui::vec2(8.0, 5.0)),
                            );
                            let mut search_changed = resp.changed();
                            if resp.changed() {
                                ui.data_mut(|d| d.remove::<Option<String>>(error_id));
                            }

                            if design::command_button(ui, "Browse").clicked() {
                                if let Some(path) = rfd::FileDialog::new()
                                    .add_filter("Executable", &["exe"])
                                    .set_title("Select executable to watch")
                                    .pick_file()
                                {
                                    if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
                                        let result = add_rule(name, config, tx);
                                        ui.data_mut(|d| d.insert_temp(error_id, result.err()));
                                    }
                                }
                            }

                            let submit = design::accent_command_button(ui, "Add").clicked()
                                || (resp.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)));

                            if submit {
                                let result = add_rule(&text, config, tx);
                                if result.is_ok() {
                                    text.clear();
                                    search_changed = true;
                                }
                                ui.data_mut(|d| d.insert_temp(error_id, result.err()));
                            }
                            search_changed
                        })
                        .inner;
                    ui.label("Filter by name or path. Add an exact name, a whole-name wildcard (* or ?), or a regex: expression.");
                    if let Some(error) =
                        ui.data(|d| d.get_temp::<Option<String>>(error_id).flatten())
                    {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }

                    ui.add_space(design::spacing::ROW_GAP);

                    let available_height = ui.available_height();
                    self.refresh(
                        &state.all_running_processes,
                        &state.watch_rules,
                        &text,
                        search_changed,
                    );
                    ui.data_mut(|d| d.insert_temp(id, text));
                    let (to_remove, to_promote) = if ui.available_width() >= MIN_SPLIT_WIDTH {
                        let list_height = (available_height - 38.0).max(96.0);
                        ui.columns(2, |columns| {
                            let remove = render_rules(&mut columns[0], state, config, list_height);
                            let promote = self.render_running(
                                &mut columns[1],
                                state,
                                list_height,
                                search_changed,
                            );
                            (remove, promote)
                        })
                    } else {
                        let list_height = (available_height * 0.5 - 44.0).max(64.0);
                        let remove = render_rules(ui, state, config, list_height);
                        ui.add_space(design::spacing::SECTION_GAP);
                        let promote = self.render_running(ui, state, list_height, search_changed);
                        (remove, promote)
                    };

                    if let Some(index) = to_remove {
                        let rule = config.watchlist.processes.remove(index);
                        match crate::config::save(config) {
                            Ok(()) => {
                                let _ = tx.send(MonitorCommand::UpdateWatchlist(
                                    config.watchlist.processes.clone(),
                                ));
                            }
                            Err(error) => {
                                config.watchlist.processes.insert(index, rule);
                                ui.data_mut(|d| {
                                    d.insert_temp(
                                        error_id,
                                        Some(format!("Could not remove watch rule: {error}")),
                                    )
                                });
                            }
                        }
                    }

                    if let Some(index) = to_promote {
                        let result = add_rule(&state.all_running_processes[index].name, config, tx);
                        ui.data_mut(|d| d.insert_temp(error_id, result.err()));
                    }
                },
            );
        });
    }

    fn render_running(
        &self,
        ui: &mut Ui,
        state: &AppState,
        list_height: f32,
        search_changed: bool,
    ) -> Option<usize> {
        list_heading(ui, "Running apps");
        let processes = &state.all_running_processes;
        if !self.has_unwatched {
            ui.label("No unwatched running apps.");
            return None;
        }
        if self.rows.is_empty() {
            ui.label("No running apps match your search.");
            return None;
        }

        let mut to_promote = None;
        ui.push_id("running_now", |ui| {
            let mut table = watch_table(ui, list_height);
            if search_changed {
                table = table.vertical_scroll_offset(0.0);
            }
            table.body(|body| {
                body.rows(WATCH_ROW_HEIGHT, self.rows.len(), |mut row| {
                    let index = self.rows[row.index()];
                    let proc = &processes[index];
                    row.col(|ui| {
                        if design::icon_button(ui, "+", "Add to watch list", design::color::SUCCESS)
                            .clicked()
                        {
                            to_promote = Some(index);
                        }
                    });
                    row.col(|ui| {
                        let response = ui.add(egui::Label::new(&proc.name).truncate());
                        response.on_hover_text(proc.path.as_deref().unwrap_or(&proc.name));
                    });
                });
            });
        });
        to_promote
    }

    fn refresh(
        &mut self,
        processes: &Arc<Vec<RunningProcess>>,
        rules: &Arc<WatchRules>,
        search: &str,
        search_changed: bool,
    ) -> bool {
        if !search_changed
            && self
                .source
                .as_ref()
                .is_some_and(|(old_processes, old_rules)| {
                    Arc::ptr_eq(old_processes, processes) && Arc::ptr_eq(old_rules, rules)
                })
        {
            return false;
        }

        self.source = Some((Arc::clone(processes), Arc::clone(rules)));
        self.rows.clear();
        self.has_unwatched = false;
        let query = search.trim().to_lowercase();
        for (index, proc) in processes.iter().enumerate() {
            if rules.matches(&proc.name) {
                continue;
            }
            self.has_unwatched = true;
            if query.is_empty()
                || proc.name.to_lowercase().contains(&query)
                || proc
                    .path
                    .as_ref()
                    .is_some_and(|path| path.to_lowercase().contains(&query))
            {
                self.rows.push(index);
            }
        }
        true
    }
}

fn watch_table(ui: &mut Ui, list_height: f32) -> TableBuilder<'_> {
    TableBuilder::new(ui)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .max_scroll_height(list_height)
        .min_scrolled_height(0.0)
        .column(Column::exact(ACTION_COLUMN_WIDTH))
        .column(Column::remainder().clip(true))
}

fn list_heading(ui: &mut Ui, title: &str) {
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), design::spacing::CONTROL_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| ui.strong(title),
    );
}

fn render_rules(ui: &mut Ui, state: &AppState, config: &Config, list_height: f32) -> Option<usize> {
    list_heading(ui, "Watch rules");
    if config.watchlist.processes.is_empty() {
        ui.label("No watch rules yet.");
        return None;
    }

    let mut to_remove = None;
    ui.push_id("watch_rules", |ui| {
        watch_table(ui, list_height).body(|body| {
            body.rows(
                WATCH_ROW_HEIGHT,
                config.watchlist.processes.len(),
                |mut row| {
                    let index = row.index();
                    let rule = &config.watchlist.processes[index];
                    row.col(|ui| {
                        if design::icon_button(
                            ui,
                            "-",
                            "Remove from watch list",
                            design::color::DANGER,
                        )
                        .clicked()
                        {
                            to_remove = Some(index);
                        }
                    });
                    row.col(|ui| {
                        if let Some(error) = state.watch_rules.errors.get(rule) {
                            ui.colored_label(ui.visuals().error_fg_color, "Invalid rule")
                                .on_hover_text(error);
                        }
                        ui.add(egui::Label::new(rule).truncate())
                            .on_hover_text(rule);
                    });
                },
            );
        });
    });
    to_remove
}

fn add_rule(
    name: &str,
    config: &mut Config,
    tx: &mpsc::Sender<MonitorCommand>,
) -> Result<(), String> {
    let normalized = crate::watch::validate(name)?;
    if config.watchlist.processes.contains(&normalized) {
        return Ok(());
    }
    config.watchlist.processes.push(normalized);
    if let Err(error) = crate::config::save(config) {
        config.watchlist.processes.pop();
        return Err(format!("Could not save watch rule: {error}"));
    }
    let _ = tx.send(MonitorCommand::UpdateWatchlist(
        config.watchlist.processes.clone(),
    ));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filters_large_snapshots_by_name_and_path_without_rebuilding_stable_rows() {
        let mut picker = Picker::default();
        let processes = Arc::new(
            (0..4096)
                .map(|i| RunningProcess {
                    name: format!("App{i:04}.exe"),
                    path: (i == 4095).then(|| r"C:\Tools\Édition\App4095.exe".to_owned()),
                })
                .collect(),
        );
        let rules = Arc::new(WatchRules::new(&["app000?.exe".to_owned()]));

        assert!(picker.refresh(&processes, &rules, "", false));
        assert_eq!(picker.rows.len(), 4086);
        assert_eq!(picker.rows[0], 10);
        assert!(!picker.refresh(&Arc::clone(&processes), &Arc::clone(&rules), "", false));

        assert!(picker.refresh(&processes, &rules, " APP0042 ", true));
        assert_eq!(picker.rows, [42]);
        assert!(picker.refresh(&processes, &rules, r"tools\édition", true));
        assert_eq!(picker.rows, [4095]);
        assert!(picker.refresh(&processes, &rules, "", true));
        assert_eq!(picker.rows.len(), 4086);

        let all_watched = Arc::new(WatchRules::new(&["app*.exe".to_owned()]));
        assert!(picker.refresh(&processes, &all_watched, "", false));
        assert!(picker.rows.is_empty());
        assert!(!picker.has_unwatched);

        let replacement = Arc::new(vec![RunningProcess {
            name: "Other.exe".to_owned(),
            path: None,
        }]);
        assert!(picker.refresh(&replacement, &all_watched, "", false));
        assert_eq!(picker.rows, [0]);
        assert!(picker.has_unwatched);
    }
}
