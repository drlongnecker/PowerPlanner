use std::path::PathBuf;

#[cfg(windows)]
pub(crate) struct Instance(windows::Win32::Foundation::HANDLE);

#[cfg(not(windows))]
pub(crate) struct Instance;

impl Instance {
    pub(crate) fn acquire() -> anyhow::Result<Option<Self>> {
        #[cfg(windows)]
        {
            Self::acquire_named(windows::core::w!("Local\\PowerPlanner.Interactive"))
        }
        #[cfg(not(windows))]
        Ok(Some(Self))
    }

    #[cfg(windows)]
    fn acquire_named(name: windows::core::PCWSTR) -> anyhow::Result<Option<Self>> {
        use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
        use windows::Win32::System::Threading::CreateMutexW;

        let handle = unsafe { CreateMutexW(None, false, name)? };
        let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        Ok((!existed).then_some(instance))
    }
}

#[cfg(windows)]
impl Drop for Instance {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

const RECOVERY_ATTEMPTS: usize = 3;

pub(crate) fn supervise() -> anyhow::Result<()> {
    #[cfg(windows)]
    let Some(_supervisor) =
        Instance::acquire_named(windows::core::w!("Local\\PowerPlanner.Supervisor"))?
    else {
        return Ok(());
    };
    let exe = std::env::current_exe()?;
    recover_process(
        || {
            let status = std::process::Command::new(&exe)
                .arg("--scheduled-worker")
                .status()?;
            let code = status.code().unwrap_or(1);
            Ok((!matches!(code as u32, 0 | 0xc000_013a | 0xc000_02eb)).then_some(code))
        },
        |attempt, code| {
            let message = format!(
                "Scheduled monitor exited with {code} (attempt {})",
                attempt + 1
            );
            if !recovery_paths().0.exists() {
                failed(&message);
            } else {
                log::error!("{message}");
            }
            if attempt < RECOVERY_ATTEMPTS {
                log::info!("Retrying scheduled monitor in one minute");
                std::thread::sleep(std::time::Duration::from_secs(60));
            }
        },
    )
}

fn recover_process(
    mut worker: impl FnMut() -> anyhow::Result<Option<i32>>,
    mut on_failure: impl FnMut(usize, i32),
) -> anyhow::Result<()> {
    for attempt in 0..=RECOVERY_ATTEMPTS {
        let Some(code) = worker()? else {
            return Ok(());
        };
        on_failure(attempt, code);
    }
    anyhow::bail!("Scheduled monitor failed after {RECOVERY_ATTEMPTS} retries")
}

fn recovery_paths() -> (PathBuf, PathBuf) {
    let dir = crate::config::config_path().with_file_name("startup");
    (
        dir.with_extension("failure"),
        dir.with_extension("recovery"),
    )
}

pub(crate) fn failed(reason: &str) {
    log::error!("{reason}");
    let (failure, _) = recovery_paths();
    let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    if let Err(err) = std::fs::write(failure, format!("{time}: {reason}")) {
        log::warn!("Could not record startup failure: {err}");
    }
}

pub(crate) fn last_recovery(scheduled: bool) -> Option<String> {
    let (failure, recovery) = recovery_paths();
    if scheduled {
        if let Ok(reason) = std::fs::read_to_string(&failure) {
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let record = format!("Scheduled launch at {time}. Previous failure: {reason}");
            match std::fs::write(&recovery, &record) {
                Ok(()) => {
                    let _ = std::fs::remove_file(failure);
                    log::info!("{record}");
                }
                Err(err) => log::warn!("Could not record scheduled recovery: {err}"),
            }
            return Some(record);
        }
    }
    std::fs::read_to_string(recovery).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn duplicate_session_instance_is_rejected_until_first_exits() {
        let name = windows::core::w!("Local\\PowerPlanner.Test.Interactive");
        let first = Instance::acquire_named(name).unwrap().unwrap();
        assert!(Instance::acquire_named(name).unwrap().is_none());
        drop(first);
        assert!(Instance::acquire_named(name).unwrap().is_some());
    }

    #[test]
    fn scheduled_recovery_stops_on_clean_exit_or_after_three_retries() {
        let mut statuses = [Some(1), None].into_iter();
        let mut failures = Vec::new();
        recover_process(
            || Ok(statuses.next().unwrap()),
            |attempt, _| failures.push(attempt),
        )
        .unwrap();
        assert_eq!(failures, [0]);

        failures.clear();
        assert!(recover_process(|| Ok(Some(1)), |attempt, _| failures.push(attempt)).is_err());
        assert_eq!(failures, [0, 1, 2, 3]);
    }
}
