pub(crate) mod dashboard;
pub(crate) mod design;
pub(crate) mod history;
pub(crate) mod power_usage;
pub(crate) mod report;
pub(crate) mod settings;
pub(crate) mod watched;

use crate::{
    config::Config,
    types::{AppState, MonitorCommand},
};
use egui::{self, RichText, Ui};
use std::sync::mpsc;

pub(crate) fn plan_controls(
    ui: &mut Ui,
    state: &AppState,
    config: &Config,
    tx: &mpsc::Sender<MonitorCommand>,
) {
    egui::Frame::none()
        .fill(ui.visuals().faint_bg_color)
        .inner_margin(egui::Margin::symmetric(design::spacing::PAGE_X, 8.0))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let current = state
                    .current_plan
                    .as_ref()
                    .map_or("Unknown", |plan| plan.name.as_str());
                let mode = if state.forced_plan.is_some() {
                    "Manual override"
                } else {
                    "Automatic"
                };
                ui.vertical(|ui| {
                    ui.set_max_width(240.0);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add(egui::Label::new(RichText::new(current).strong()).truncate())
                        .on_hover_text(current);
                    ui.label(
                        RichText::new(mode)
                            .size(design::type_size::HELP)
                            .color(design::muted_text(ui.visuals())),
                    );
                });
                ui.separator();

                let forced = state.forced_plan.as_ref().map(|plan| plan.guid.as_str());
                for (label, guid, command) in [
                    (
                        "Standard",
                        &config.general.standard_plan_guid,
                        MonitorCommand::ForceConfiguredStandard,
                    ),
                    (
                        "High Performance",
                        &config.general.performance_plan_guid,
                        MonitorCommand::ForceConfiguredPerformance,
                    ),
                ] {
                    if ui
                        .add_enabled(
                            !guid.is_empty(),
                            egui::Button::new(label).selected(forced == Some(guid.as_str())),
                        )
                        .clicked()
                    {
                        let _ = tx.send(command);
                    }
                }
                if ui
                    .add_enabled(
                        forced.is_some() || state.manual_switch_error.is_some(),
                        egui::Button::new("Resume Auto"),
                    )
                    .clicked()
                {
                    let _ = tx.send(MonitorCommand::ForcePlan(None));
                }
            });
            if let Some(error) = &state.manual_switch_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }
        });
    ui.separator();
}

#[cfg(test)]
#[test]
fn plan_bar_supports_keyboard_switching_in_both_themes() {
    let mut config = Config::default();
    config.general.standard_plan_guid = "standard".into();
    config.general.performance_plan_guid = "performance".into();
    let state = AppState::default();
    for (width, visuals) in [
        (1080.0, egui::Visuals::light()),
        (1280.0, egui::Visuals::dark()),
    ] {
        let ctx = egui::Context::default();
        ctx.set_visuals(visuals);
        ctx.style_mut(design::style_controls);
        let (tx, rx) = mpsc::channel();
        for key in [None, Some(egui::Key::Tab), Some(egui::Key::Enter)] {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 780.0),
                )),
                events: key
                    .into_iter()
                    .map(|key| egui::Event::Key {
                        key,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    })
                    .collect(),
                ..Default::default()
            };
            let _ = ctx.run(input, |ctx| {
                egui::CentralPanel::default()
                    .show(ctx, |ui| plan_controls(ui, &state, &config, &tx));
            });
        }
        assert!(matches!(
            rx.try_recv(),
            Ok(MonitorCommand::ForceConfiguredStandard)
        ));
    }
}

pub(crate) fn padded_page(ui: &mut Ui, add_contents: impl FnOnce(&mut Ui)) {
    egui::Frame::none()
        .inner_margin(egui::Margin::symmetric(
            design::spacing::PAGE_X,
            design::spacing::PAGE_Y,
        ))
        .show(ui, add_contents);
}

#[derive(Clone, PartialEq, Default)]
pub(crate) enum Nav {
    #[default]
    Dashboard,
    PowerUsage,
    WatchedApps,
    Settings,
    History,
}

#[cfg(test)]
#[allow(clippy::float_cmp)]
mod tests {
    use super::design;

    #[test]
    fn design_tokens_keep_settings_and_dashboard_on_one_scale() {
        assert_eq!(design::type_size::SECTION_TITLE, 18.0);
        assert_eq!(design::type_size::LABEL, 14.0);
        assert_eq!(design::type_size::HELP, 12.5);
        assert_eq!(design::type_size::NAV, 14.0);
        assert_eq!(design::spacing::SECTION_GAP, 12.0);
        assert_eq!(design::spacing::NAV_ROW_HEIGHT, 40.0);
        assert_eq!(design::radius::SECTION, 8.0);
    }

    #[test]
    fn nav_includes_power_usage_as_own_surface() {
        assert!(matches!(super::Nav::PowerUsage, super::Nav::PowerUsage));
    }

    #[test]
    fn status_badge_copy_is_consistent_for_enabled_states() {
        assert_eq!(design::enabled_status_text(true), "On");
        assert_eq!(design::enabled_status_text(false), "Off");
        assert_eq!(design::registered_status_text(true), "Registered");
        assert_eq!(design::registered_status_text(false), "Not registered");
    }
}
