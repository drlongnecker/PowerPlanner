// src/main.rs
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod automation;
mod config;
mod db;
mod energy;
mod idle;
mod lifecycle;
mod monitor;
mod power;
mod process_qos;
mod relocate;
mod scheduler;
mod tray;
mod types;
mod ui;
mod watch;

use power::{PowerApi, WindowsPowerApi};
use std::sync::{mpsc, Arc, OnceLock, RwLock};

const LOGO_PNG: &[u8] = include_bytes!("../planner.png");

fn main() -> std::process::ExitCode {
    setup_logging();
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some(std::ffi::OsStr::new("--scheduled")) {
        return match lifecycle::supervise() {
            Ok(()) => std::process::ExitCode::SUCCESS,
            Err(err) => {
                log::error!("Scheduled PowerPlanner stopped: {err:#}");
                std::process::ExitCode::FAILURE
            }
        };
    }
    match run(mode.as_deref() == Some(std::ffi::OsStr::new("--scheduled-worker"))) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            lifecycle::failed(&format!("{err:#}"));
            std::process::ExitCode::FAILURE
        }
    }
}

fn run(scheduled: bool) -> anyhow::Result<()> {
    let Some(mut instance) = lifecycle::Instance::acquire()? else {
        log::info!("PowerPlanner already running in this session");
        return Ok(());
    };
    log::info!("PowerPlanner starting (scheduled: {scheduled})");

    // Step 1: Relocate check
    if !scheduled {
        if let relocate::RelocateAction::Needed { suggested } = relocate::check() {
            if prompt_relocate(&suggested) {
                match relocate::copy_exe_to(&suggested) {
                    Ok(()) => {
                        drop(instance);
                        match relocate::launch_detached(&suggested) {
                            Ok(()) => return Ok(()),
                            Err(err) => log::warn!("Relocated copy could not start: {err:#}"),
                        }
                        let Some(reacquired) = lifecycle::Instance::acquire()? else {
                            return Ok(());
                        };
                        instance = reacquired;
                    }
                    Err(err) => log::warn!("Could not copy PowerPlanner: {err:#}"),
                }
            }
        }
    }
    let _instance = instance;

    // Step 2: Config
    let (mut config, is_first_run) = config::load_or_default();

    // Step 3: Database
    let db_conn = db::open()?;

    // Step 4: Power API
    let power: Arc<dyn PowerApi> = Arc::new(WindowsPowerApi);

    // Step 5: Enumerate plans; detect initial plan
    let available_plans = power.enumerate_plans().unwrap_or_default();
    let active_plan = power.get_active_plan().ok();
    config::initialize_plan_selection(
        &mut config,
        &available_plans,
        active_plan.as_ref(),
        is_first_run,
    );
    if is_first_run {
        let _ = config::save(&config);
        log::info!("First run — config written with runtime power plan defaults");
    }

    // Step 5b: Task Scheduler status is checked asynchronously by the UI.

    // Step 7: Build shared AppState; pre-populate history from DB so it survives restarts
    let initial_plan = active_plan.or_else(|| power.get_active_plan().ok());
    let initial_events: std::collections::VecDeque<types::PowerEvent> =
        db::query_recent(&db_conn, 50)
            .unwrap_or_default()
            .into_iter()
            .collect();
    let initial_cpu_history: std::collections::VecDeque<types::CpuHistoryPoint> =
        db::query_dashboard_samples_recent(&db_conn, 120)
            .unwrap_or_default()
            .into_iter()
            .collect();
    let app_state = Arc::new(RwLock::new(types::AppState {
        available_plans: available_plans.clone(),
        current_plan: initial_plan,
        recent_events: Arc::new(initial_events),
        cpu_history: Arc::new(initial_cpu_history),
        ..Default::default()
    }));

    // Step 8: Spawn monitor thread
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let repaint_ctx: Arc<OnceLock<egui::Context>> = Arc::new(OnceLock::new());
    let state = Arc::clone(&app_state);
    let power_clone = Arc::clone(&power);
    let cfg = config.clone();
    let ctx_holder = Arc::clone(&repaint_ctx);
    let monitor = std::thread::Builder::new()
        .name("power-monitor".into())
        .spawn(move || {
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                monitor::run(cfg, state, cmd_rx, db_conn, power_clone, ctx_holder)
            })) {
                Ok(true) => {}
                outcome => {
                    let reason = match &outcome {
                        Err(panic) => panic
                            .downcast_ref::<String>()
                            .map(String::as_str)
                            .or_else(|| panic.downcast_ref::<&str>().copied())
                            .unwrap_or("unknown panic"),
                        Ok(_) => "command channel closed",
                    };
                    lifecycle::failed(&format!("Power monitor stopped unexpectedly: {reason}"));
                    std::process::exit(1);
                }
            }
        })?;

    // Step 9: Log startup event
    if let Ok(conn) = db::open() {
        let plan_name = power
            .get_active_plan()
            .map_or_else(|_| "Unknown".into(), |p| p.name);
        let _ = db::insert_event(
            &conn,
            &types::PowerEvent {
                ts: chrono::Local::now(),
                plan_guid: config.general.standard_plan_guid.clone(),
                plan_name,
                trigger: "startup".into(),
                on_battery: false,
                battery_pct: None,
            },
        );
    }

    // Step 10: Run egui. The tray is created from the running UI loop so boot
    // startup can wait for Explorer without permanently losing tray support.
    let icon = image::load_from_memory(LOGO_PNG).ok().map(|img| {
        let rgba = img.into_rgba8();
        let (width, height) = rgba.dimensions();
        std::sync::Arc::new(egui::IconData {
            rgba: rgba.into_raw(),
            width,
            height,
        })
    });
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("PowerPlanner")
        .with_inner_size([1280.0, 780.0])
        .with_min_inner_size([1080.0, 780.0]);
    if let Some(icon_data) = icon {
        viewport = viewport.with_icon(icon_data);
    }
    let (follow_system_theme, default_theme) = match config.general.appearance_mode {
        config::AppearanceMode::System => (true, eframe::Theme::Dark),
        config::AppearanceMode::Light => (false, eframe::Theme::Light),
        config::AppearanceMode::Dark => (false, eframe::Theme::Dark),
    };
    let options = eframe::NativeOptions {
        viewport,
        follow_system_theme,
        default_theme,
        ..Default::default()
    };

    let last_recovery = lifecycle::last_recovery(scheduled);
    let monitor_cmd = cmd_tx.clone();
    let gui = eframe::run_native(
        "PowerPlanner",
        options,
        Box::new(move |cc| {
            let _ = repaint_ctx.set(cc.egui_ctx.clone());
            Ok(Box::new(app::PowerPlannerApp::new(
                app_state,
                cmd_tx,
                config,
                None,
                last_recovery,
            )))
        }),
    );
    let _ = monitor_cmd.send(types::MonitorCommand::Stop);
    monitor
        .join()
        .map_err(|_| anyhow::anyhow!("Power monitor could not shut down"))?;
    gui.map_err(|err| anyhow::anyhow!("Desktop window failed: {err}"))?;
    log::info!("PowerPlanner stopped");
    Ok(())
}

fn setup_logging() {
    let log_path = dirs::data_local_dir()
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("PowerPlanner")
        .join("powerplanner.log");

    if let Some(parent) = log_path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }

    fern::Dispatch::new()
        .format(|out, message, record| {
            out.finish(format_args!(
                "[{}] [{}] {}",
                chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
                record.level(),
                message
            ));
        })
        .level(log::LevelFilter::Info)
        .chain(std::io::stdout())
        .chain({
            match fern::log_file(&log_path) {
                Ok(f) => Box::new(f) as Box<dyn std::io::Write + Send>,
                Err(_) => Box::new(std::io::sink()) as Box<dyn std::io::Write + Send>,
            }
        })
        .apply()
        .ok();
}

fn prompt_relocate(suggested: &std::path::Path) -> bool {
    #[cfg(windows)]
    {
        use windows::core::PCWSTR;
        use windows::Win32::UI::WindowsAndMessaging::{
            MessageBoxW, IDYES, MB_ICONQUESTION, MB_YESNO,
        };

        let msg = format!(
            "Run PowerPlanner from a writable location instead?\n\nCopy to {}?",
            suggested.display()
        );
        let msg_w: Vec<u16> = msg.encode_utf16().chain(std::iter::once(0)).collect();
        let title_w: Vec<u16> = "PowerPlanner"
            .encode_utf16()
            .chain(std::iter::once(0))
            .collect();

        unsafe {
            MessageBoxW(
                None,
                PCWSTR(msg_w.as_ptr()),
                PCWSTR(title_w.as_ptr()),
                MB_YESNO | MB_ICONQUESTION,
            ) == IDYES
        }
    }
    #[cfg(not(windows))]
    {
        eprintln!("Would relocate to: {:?}", suggested);
        false
    }
}
