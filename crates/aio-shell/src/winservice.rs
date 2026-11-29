//! Windows: a server the service control manager started (the service
//! `<bundle>.system.ps1` installs) speaks its protocol, with no code of the
//! app's: starting, running, then stopped once [`crate::serve`] ends. The
//! SCM's stop (or the machine's shutdown) is aio's stop
//! ([`aio::lifecycle::ask_stop`]). Stopped after one of those, or after a
//! stop that stays down (`ax stop`: [`aio::lifecycle::STAYS_DOWN`]), it
//! reports a clean stop; after any other end (an update's restart) a
//! failure, on which the service's failure actions start it again, as they
//! do after a crash.
use std::sync::{Mutex, MutexGuard};
use windows_sys::Win32::Foundation::{ERROR_CALL_NOT_IMPLEMENTED, ERROR_SERVICE_SPECIFIC_ERROR, NO_ERROR};
use windows_sys::Win32::System::Services::{
    RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SHUTDOWN, SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE,
    SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING, SERVICE_STATUS,
    SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
    StartServiceCtrlDispatcherW,
};

/// This process as the SCM's service: its status handle (0: not one, or
/// not yet), whether [`crate::serve`] is serving, whether the SCM asked the stop.
struct Scm {
    handle: usize,
    serving: bool,
    asked: bool,
}

static SCM: Mutex<Scm> = Mutex::new(Scm { handle: 0, serving: false, asked: false });

fn scm() -> MutexGuard<'static, Scm> {
    SCM.lock().unwrap_or_else(|e| e.into_inner())
}

/// Answer the SCM if it started this process (it waits 30 s for that), on a
/// thread of its own, its dispatcher's; any other start (a console, `ax`)
/// is told so at once and nothing changes.
pub fn connect() {
    _ = std::thread::Builder::new().name("aio-scm".into()).spawn(|| {
        // One service in this process: its name is ignored, but not null.
        let mut name = [0u16];
        let table = [
            SERVICE_TABLE_ENTRYW { lpServiceName: name.as_mut_ptr(), lpServiceProc: Some(service_main) },
            SERVICE_TABLE_ENTRYW { lpServiceName: std::ptr::null_mut(), lpServiceProc: None },
        ];
        // SAFETY: a null-ended table whose name outlives the call, which
        // returns once the service has stopped.
        unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
    });
}

unsafe extern "system" fn service_main(_: u32, _: *mut windows_sys::core::PWSTR) {
    let name = [0u16];
    // SAFETY: a handler of the right type, no context; an own process's
    // service name isn't checked.
    let handle = unsafe { RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control), std::ptr::null()) };
    if handle.is_null() {
        return;
    }
    let mut s = scm();
    s.handle = handle as usize;
    report(&s, if s.serving { SERVICE_RUNNING } else { SERVICE_START_PENDING }, false);
}

unsafe extern "system" fn control(code: u32, _: u32, _: *mut core::ffi::c_void, _: *mut core::ffi::c_void) -> u32 {
    match code {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            {
                let mut s = scm();
                s.asked = true;
                report(&s, SERVICE_STOP_PENDING, false);
            }
            aio::lifecycle::ask_stop();
            NO_ERROR
        }
        SERVICE_CONTROL_INTERROGATE => NO_ERROR,
        _ => ERROR_CALL_NOT_IMPLEMENTED,
    }
}

/// [`crate::serve`] serves: running, unless a stop is under way.
pub fn serving() {
    let mut s = scm();
    s.serving = true;
    if s.handle != 0 && !s.asked {
        report(&s, SERVICE_RUNNING, false);
    }
}

/// [`crate::serve`] has stopped: stopped, a failure unless the SCM asked or
/// the stop stays down.
pub fn stopped() {
    let s = scm();
    if s.handle != 0 {
        let stays_down = aio::lifecycle::exit_code() == std::process::ExitCode::from(aio::lifecycle::STAYS_DOWN);
        report(&s, SERVICE_STOPPED, !(s.asked || stays_down));
    }
}

fn report(s: &Scm, state: u32, failed: bool) {
    let status = status(state, failed);
    // SAFETY: the handle the SCM gave, valid for the process's life.
    unsafe { SetServiceStatus(s.handle as _, &status) };
}

/// The status reported in `state`; `failed`, stopped for the failure
/// actions to start it again (their flag set: not only after a crash). Pure.
fn status(state: u32, failed: bool) -> SERVICE_STATUS {
    let pending = matches!(state, SERVICE_START_PENDING | SERVICE_STOP_PENDING);
    SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: match state {
            SERVICE_START_PENDING | SERVICE_RUNNING => SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN,
            _ => 0,
        },
        dwWin32ExitCode: if failed { ERROR_SERVICE_SPECIFIC_ERROR } else { NO_ERROR },
        dwServiceSpecificExitCode: u32::from(failed),
        dwCheckPoint: u32::from(pending),
        // A start opens the stores; a stop drains them (5 s each at most).
        dwWaitHint: if pending { 30_000 } else { 0 },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stop_for_the_failure_actions_is_a_service_specific_error_and_pending_takes_its_time() {
        let failed = status(SERVICE_STOPPED, true);
        assert_eq!((failed.dwWin32ExitCode, failed.dwServiceSpecificExitCode), (ERROR_SERVICE_SPECIFIC_ERROR, 1));
        let clean = status(SERVICE_STOPPED, false);
        assert_eq!((clean.dwWin32ExitCode, clean.dwControlsAccepted, clean.dwWaitHint), (NO_ERROR, 0, 0));
        let running = status(SERVICE_RUNNING, false);
        assert_eq!(running.dwControlsAccepted, SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN);
        assert_eq!((running.dwCheckPoint, running.dwWaitHint), (0, 0));
        let stopping = status(SERVICE_STOP_PENDING, false);
        assert_eq!((stopping.dwControlsAccepted, stopping.dwCheckPoint, stopping.dwWaitHint), (0, 1, 30_000));
        assert_eq!(status(SERVICE_START_PENDING, false).dwServiceType, SERVICE_WIN32_OWN_PROCESS);
    }
}
