// src/scheduler.rs
use anyhow::Result;

// ── Public API ────────────────────────────────────────────────────────────────

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Status {
    Missing,
    Ready,
    NeedsRepair(String),
}

#[derive(Debug)]
pub(crate) enum Action {
    Check,
    Enable,
    Remove,
}

pub(crate) fn run(action: Action) -> Result<Status> {
    #[cfg(windows)]
    {
        windows_scheduler::run(action)
    }
    #[cfg(not(windows))]
    {
        anyhow::bail!("Windows Task Scheduler is unavailable ({action:?})")
    }
}

#[cfg(windows)]
mod windows_scheduler {
    use super::{Action, Status};
    use anyhow::{bail, Context, Result};
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        core::{Error, Interface, BSTR, PCWSTR, PWSTR, VARIANT},
        Win32::{
            Foundation::{
                CloseHandle, LocalFree, ERROR_ACCESS_DENIED, ERROR_FILE_NOT_FOUND,
                ERROR_INSUFFICIENT_BUFFER, ERROR_NONE_MAPPED, HANDLE, HLOCAL, VARIANT_FALSE,
                VARIANT_TRUE,
            },
            Security::{
                Authorization::ConvertSidToStringSidW, GetTokenInformation, LookupAccountNameW,
                TokenUser, PSID, SECURITY_MAX_SID_SIZE, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER,
            },
            System::{
                Com::{
                    CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
                    COINIT_MULTITHREADED,
                },
                TaskScheduler::{
                    IExecAction, ILogonTrigger, IRegisteredTask, ITaskDefinition, ITaskFolder,
                    ITaskService, TaskScheduler, TASK_ACTION_EXEC, TASK_CREATE,
                    TASK_IGNORE_REGISTRATION_TRIGGERS, TASK_INSTANCES_IGNORE_NEW,
                    TASK_LOGON_INTERACTIVE_TOKEN, TASK_RUNLEVEL_LUA, TASK_TRIGGER_LOGON,
                    TASK_UPDATE,
                },
                Threading::{GetCurrentProcess, OpenProcessToken},
            },
        },
    };

    const TASK_NAME: &str = "PowerPlanner_AutoStart";
    const ARGUMENTS: &str = "--scheduled";
    const UNLIMITED: &str = "PT0S";
    const RESTART_INTERVAL: &str = "PT1M";
    const RESTART_COUNT: i32 = 3;

    struct Apartment;

    impl Apartment {
        fn enter() -> windows::core::Result<Self> {
            unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
            Ok(Self)
        }
    }

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    fn service() -> windows::core::Result<ITaskService> {
        unsafe {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            service.Connect(&empty, &empty, &empty, &empty)?;
            Ok(service)
        }
    }

    fn sid_string(sid: PSID) -> windows::core::Result<BSTR> {
        unsafe {
            let mut text = PWSTR::null();
            ConvertSidToStringSidW(sid, &mut text)?;
            let owned = BSTR::from_wide(text.as_wide());
            let _ = LocalFree(HLOCAL(text.0.cast()));
            owned
        }
    }

    fn current_user() -> windows::core::Result<BSTR> {
        #[repr(C)]
        struct TokenUserBuffer {
            user: TOKEN_USER,
            sid: [u8; SECURITY_MAX_SID_SIZE as usize],
        }

        unsafe {
            let mut token = HANDLE::default();
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
            let mut buffer = std::mem::MaybeUninit::<TokenUserBuffer>::uninit();
            let mut written = 0;
            let result = GetTokenInformation(
                token,
                TokenUser,
                Some(buffer.as_mut_ptr().cast()),
                std::mem::size_of::<TokenUserBuffer>() as u32,
                &mut written,
            );
            let _ = CloseHandle(token);
            result?;
            sid_string((*buffer.as_ptr()).user.User.Sid)
        }
    }

    fn is_current_user(account: &BSTR, user: &BSTR) -> windows::core::Result<bool> {
        if account == user {
            return Ok(true);
        }
        if account.is_empty() {
            return Ok(false);
        }
        let name: Vec<_> = account.as_wide().iter().copied().chain([0]).collect();
        let mut sid = [0u32; SECURITY_MAX_SID_SIZE as usize / 4];
        let mut sid_len = SECURITY_MAX_SID_SIZE;
        let mut domain_len = 0;
        let mut kind = SID_NAME_USE::default();
        unsafe {
            // Legacy definitions may return an account name instead of the registered SID.
            let lookup =
                |sid, sid_len: &mut u32, domain, domain_len: &mut u32, kind: &mut SID_NAME_USE| {
                    LookupAccountNameW(
                        PCWSTR::null(),
                        PCWSTR(name.as_ptr()),
                        sid,
                        sid_len,
                        domain,
                        domain_len,
                        kind,
                    )
                };
            match lookup(
                PSID(std::ptr::null_mut()),
                &mut sid_len,
                PWSTR::null(),
                &mut domain_len,
                &mut kind,
            ) {
                Err(error) if error.code() == ERROR_NONE_MAPPED.to_hresult() => return Ok(false),
                Err(error) if error.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
                result => result?,
            }
            let mut domain = vec![0; domain_len as usize];
            let sid_ptr = PSID(sid.as_mut_ptr().cast());
            lookup(
                sid_ptr,
                &mut sid_len,
                PWSTR(domain.as_mut_ptr()),
                &mut domain_len,
                &mut kind,
            )?;
            Ok(&sid_string(sid_ptr)? == user)
        }
    }

    macro_rules! get {
        ($object:expr, $method:ident) => {{
            let mut value = Default::default();
            $object.$method(&mut value)?;
            value
        }};
    }

    fn definition(
        service: &ITaskService,
        user: &BSTR,
        exe: &BSTR,
    ) -> windows::core::Result<ITaskDefinition> {
        unsafe {
            let def = service.NewTask(0)?;
            let principal = def.Principal()?;
            principal.SetUserId(user)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;

            let trigger: ILogonTrigger = def.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast()?;
            trigger.SetUserId(user)?;
            trigger.SetEnabled(VARIANT_TRUE)?;
            trigger.SetExecutionTimeLimit(&BSTR::from(UNLIMITED))?;

            let exec: IExecAction = def.Actions()?.Create(TASK_ACTION_EXEC)?.cast()?;
            exec.SetPath(exe)?;
            exec.SetArguments(&BSTR::from(ARGUMENTS))?;

            let settings = def.Settings()?;
            settings.SetEnabled(VARIANT_TRUE)?;
            settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            settings.SetExecutionTimeLimit(&BSTR::from(UNLIMITED))?;
            settings.SetRestartInterval(&BSTR::from(RESTART_INTERVAL))?;
            settings.SetRestartCount(RESTART_COUNT)?;
            settings.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            Ok(def)
        }
    }

    fn verify(def: &ITaskDefinition, user: &BSTR, exe: &BSTR, enabled: bool) -> Result<Status> {
        macro_rules! require {
            ($condition:expr, $reason:literal) => {
                if !($condition) {
                    return Ok(Status::NeedsRepair($reason.into()));
                }
            };
        }

        unsafe {
            let actions = def.Actions()?;
            require!(get!(actions, Count) == 1, "Expected one launch action.");
            let action = actions.get_Item(1)?;
            require!(
                get!(action, Type) == TASK_ACTION_EXEC,
                "The launch action is not an executable."
            );
            let exec: IExecAction = action.cast()?;
            require!(
                get!(exec, Path) == *exe,
                "The task points to a different executable."
            );
            require!(
                get!(exec, Arguments) == ARGUMENTS && get!(exec, WorkingDirectory).is_empty(),
                "The task has different launch arguments or a custom working directory."
            );

            let principal = def.Principal()?;
            require!(
                is_current_user(&get!(principal, UserId), user)?
                    && get!(principal, GroupId).is_empty()
                    && get!(principal, LogonType) == TASK_LOGON_INTERACTIVE_TOKEN
                    && get!(principal, RunLevel) == TASK_RUNLEVEL_LUA,
                "The task is not set to run interactively as the current user at normal privilege."
            );

            let triggers = def.Triggers()?;
            require!(get!(triggers, Count) == 1, "Expected one sign-in trigger.");
            let trigger = triggers.get_Item(1)?;
            require!(
                get!(trigger, Type) == TASK_TRIGGER_LOGON,
                "The task does not trigger at sign-in."
            );
            let trigger: ILogonTrigger = trigger.cast()?;
            let repetition = trigger.Repetition()?;
            let trigger_limit = get!(trigger, ExecutionTimeLimit);
            let delay = get!(trigger, Delay);
            require!(
                is_current_user(&get!(trigger, UserId), user)?
                    && get!(trigger, Enabled) == VARIANT_TRUE
                    && get!(trigger, StartBoundary).is_empty()
                    && get!(trigger, EndBoundary).is_empty()
                    && (delay.is_empty() || delay == UNLIMITED)
                    && (trigger_limit.is_empty() || trigger_limit == UNLIMITED)
                    && get!(repetition, Interval).is_empty(),
                "The sign-in trigger is disabled, restricted, or not specific to the current user."
            );

            let settings = def.Settings()?;
            require!(
                enabled && get!(settings, Enabled) == VARIANT_TRUE,
                "The task is disabled."
            );
            require!(
                get!(settings, DisallowStartIfOnBatteries) == VARIANT_FALSE
                    && get!(settings, StopIfGoingOnBatteries) == VARIANT_FALSE
                    && get!(settings, RunOnlyIfIdle) == VARIANT_FALSE
                    && get!(settings, RunOnlyIfNetworkAvailable) == VARIANT_FALSE
                    && get!(settings, ExecutionTimeLimit) == UNLIMITED,
                "The task has battery, runtime, idle, or network restrictions."
            );
            require!(
                get!(settings, RestartCount) == RESTART_COUNT
                    && get!(settings, RestartInterval) == RESTART_INTERVAL
                    && get!(settings, MultipleInstances) == TASK_INSTANCES_IGNORE_NEW,
                "The task has a different restart or multiple-instance policy."
            );
        }
        Ok(Status::Ready)
    }

    fn missing(error: &Error) -> bool {
        error.code() == ERROR_FILE_NOT_FOUND.to_hresult()
    }

    fn lookup(folder: &ITaskFolder, name: &BSTR) -> windows::core::Result<Option<IRegisteredTask>> {
        match unsafe { folder.GetTask(name) } {
            Ok(task) => Ok(Some(task)),
            Err(error) if missing(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }

    fn owns_task(task: &IRegisteredTask, user: &BSTR) -> Result<()> {
        unsafe {
            let principal = task.Definition()?.Principal()?;
            if !is_current_user(&get!(principal, UserId), user)? {
                bail!("The existing sign-in task belongs to another account. PowerPlanner will not change it.");
            }
        }
        Ok(())
    }

    fn exe_path() -> Result<BSTR> {
        let exe = std::env::current_exe().context("Finding the current PowerPlanner executable")?;
        Ok(BSTR::from_wide(
            &exe.as_os_str().encode_wide().collect::<Vec<_>>(),
        )?)
    }

    fn readback(folder: &ITaskFolder, name: &BSTR, user: &BSTR, exe: &BSTR) -> Result<Status> {
        let Some(task) = lookup(folder, name)? else {
            return Ok(Status::Missing);
        };
        unsafe {
            verify(
                &task.Definition()?,
                user,
                exe,
                task.Enabled()? == VARIANT_TRUE,
            )
        }
    }

    fn operate(action: Action) -> Result<Status> {
        let _apartment = Apartment::enter().context("Initializing COM")?;
        let service = service().context("Connecting to Task Scheduler")?;
        let user = current_user().context("Reading the current Windows user SID")?;
        let name = BSTR::from(TASK_NAME);
        let folder = unsafe { service.GetFolder(&BSTR::from("\\")) }?;
        match action {
            Action::Check => readback(&folder, &name, &user, &exe_path()?),
            Action::Enable => {
                let existing = lookup(&folder, &name)?;
                let mode = if let Some(task) = existing {
                    owns_task(&task, &user)?;
                    TASK_UPDATE
                } else {
                    TASK_CREATE
                };
                let exe = exe_path()?;
                let def = definition(&service, &user, &exe)?;
                let empty = VARIANT::default();
                let credential = VARIANT::from(user.clone());
                unsafe {
                    folder.RegisterTaskDefinition(
                        &name,
                        &def,
                        mode.0 | TASK_IGNORE_REGISTRATION_TRIGGERS.0,
                        &credential,
                        &empty,
                        TASK_LOGON_INTERACTIVE_TOKEN,
                        &empty,
                    )
                }
                .context("Registering the sign-in task")?;
                match readback(&folder, &name, &user, &exe)? {
                    Status::Missing => bail!("The sign-in task was not found after registration."),
                    status => Ok(status),
                }
            }
            Action::Remove => {
                if let Some(task) = lookup(&folder, &name)? {
                    owns_task(&task, &user)?;
                    match unsafe { folder.DeleteTask(&name, 0) } {
                        Err(error) if missing(&error) => {}
                        result => result.context("Removing the sign-in task")?,
                    }
                    if lookup(&folder, &name)?.is_some() {
                        bail!("The sign-in task is still present after removal.");
                    }
                }
                Ok(Status::Missing)
            }
        }
    }

    pub(super) fn run(action: Action) -> Result<Status> {
        operate(action).map_err(|error| {
            if error.downcast_ref::<Error>().is_some_and(|error| {
                error.code() == ERROR_ACCESS_DENIED.to_hresult()
            }) {
                error.context("Task Scheduler denied access. An administrator may need to remove a protected legacy task. PowerPlanner does not request elevation")
            } else {
                error
            }
        })
    }

    #[cfg(test)]
    pub(super) fn test_readback() -> Result<()> {
        let _apartment = Apartment::enter()?;
        let service = service()?;
        let user = current_user()?;
        let current = BSTR::from(r"C:\Apps & Tools\PowerPlanner.exe");
        let def = definition(&service, &user, &current)?;
        assert_eq!(verify(&def, &user, &current, true)?, Status::Ready);
        let old = BSTR::from(r"C:\Old\PowerPlanner.exe");
        assert_eq!(
            verify(&def, &user, &old, true)?,
            Status::NeedsRepair("The task points to a different executable.".into())
        );

        unsafe {
            let settings = def.Settings()?;
            assert_eq!(get!(settings, RestartCount), 3);
            assert_eq!(get!(settings, RestartInterval), "PT1M");
            assert_eq!(get!(settings, MultipleInstances), TASK_INSTANCES_IGNORE_NEW);
            assert_eq!(
                verify(&def, &user, &current, false)?,
                Status::NeedsRepair("The task is disabled.".into())
            );
            let trigger: ILogonTrigger = def.Triggers()?.get_Item(1)?.cast()?;
            trigger.SetUserId(&BSTR::new())?;
            assert_eq!(verify(&def, &user, &current, true)?,
                Status::NeedsRepair("The sign-in trigger is disabled, restricted, or not specific to the current user.".into()));
            trigger.SetUserId(&user)?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT72H"))?;
            assert_eq!(
                verify(&def, &user, &current, true)?,
                Status::NeedsRepair(
                    "The task has battery, runtime, idle, or network restrictions.".into()
                )
            );
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            settings.SetStopIfGoingOnBatteries(VARIANT_TRUE)?;
            assert_eq!(
                verify(&def, &user, &current, true)?,
                Status::NeedsRepair(
                    "The task has battery, runtime, idle, or network restrictions.".into()
                )
            );
        }
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn test_missing_hresult() {
        assert!(missing(&Error::from_hresult(
            ERROR_FILE_NOT_FOUND.to_hresult()
        )));
        assert!(!missing(&Error::from_hresult(
            ERROR_ACCESS_DENIED.to_hresult()
        )));
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn task_readback_rejects_stale_paths_and_restricted_runtime() -> Result<()> {
        windows_scheduler::test_readback()
    }

    #[cfg(windows)]
    #[test]
    fn access_denied_is_not_missing() {
        windows_scheduler::test_missing_hresult();
    }
}
