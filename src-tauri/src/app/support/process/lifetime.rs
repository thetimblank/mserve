//! Ties server processes to the lifetime of mserve: a job object on Windows, process groups and exit hooks on Unix.

use std::process::{Child, Command};

/// Ties `child` to mserve's lifetime. Best-effort: if the job can't be created
/// or the assignment fails we still run the server, we just lose the
/// die-with-the-app guarantee.
#[cfg(windows)]
pub(in crate::app) fn tie_child_to_app_lifetime(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };

    /// The app-lifetime job handle. Intentionally never closed: the OS closes
    /// it when the mserve process terminates, which is exactly the trigger for
    /// KILL_ON_JOB_CLOSE.
    struct JobHandle(isize);
    // SAFETY: a job object handle is a kernel handle; using it from multiple
    // threads for AssignProcessToJobObject is supported by the API.
    unsafe impl Send for JobHandle {}
    unsafe impl Sync for JobHandle {}

    static APP_JOB: OnceLock<Option<JobHandle>> = OnceLock::new();

    let job = APP_JOB.get_or_init(|| unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return None;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            windows_sys::Win32::Foundation::CloseHandle(handle);
            return None;
        }
        Some(JobHandle(handle as isize))
    });

    if let Some(job) = job {
        unsafe {
            AssignProcessToJobObject(job.0 as _, child.as_raw_handle());
        }
    }
}

#[cfg(unix)]
pub(in crate::app) fn tie_child_to_app_lifetime(child: &Child) {
    unix_lifetime::track_process_group(child.id());
}

#[cfg(not(any(windows, unix)))]
pub(in crate::app) fn tie_child_to_app_lifetime(_child: &Child) {}

/// Forgets a reaped child's process group so the exit hooks don't SIGKILL its
/// pgid later, by which time the PID may belong to an unrelated group. No-op on
/// Windows, where the job object tracks live processes itself.
pub(in crate::app) fn release_child_from_app_lifetime(pid: u32) {
    #[cfg(unix)]
    unix_lifetime::untrack_process_group(pid);
    #[cfg(not(unix))]
    {
        let _ = pid;
    }
}

/// Configures `command` so the spawned child (and everything it spawns) can be
/// signalled as one unit. On Unix this puts the child in its own process group
/// (pgid = its pid), which [`kill_process_tree`] and the exit hooks rely on.
/// No-op on Windows, where the job object plays this role.
pub(in crate::app) fn isolate_in_own_process_group(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = command;
    }
}

/// SIGKILLs the child's whole process group on Unix. `Child::kill` only signals
/// the direct process, so anything the server spawned would survive; the child
/// was made its own group leader by [`isolate_in_own_process_group`]. No-op on
/// Windows, where the job object / `taskkill /T` covers the subtree.
pub(in crate::app) fn kill_child_process_group(child: &Child) {
    #[cfg(unix)]
    if let Ok(pgid) = i32::try_from(child.id()) {
        unsafe {
            libc::kill(-pgid, libc::SIGKILL);
        }
    }
    #[cfg(not(unix))]
    {
        let _ = child;
    }
}

/// Signal-safe registry of the process groups mserve spawned, killed as a whole
/// when mserve exits. Fixed-size atomics only: the cleanup runs inside `atexit`
/// and signal handlers, where allocation and locks are off-limits.
#[cfg(unix)]
mod unix_lifetime {
    use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};

    const MAX_TRACKED: usize = 256;
    static TRACKED_PGIDS: [AtomicI32; MAX_TRACKED] = [const { AtomicI32::new(0) }; MAX_TRACKED];
    static HOOKS_INSTALLED: AtomicBool = AtomicBool::new(false);

    pub(super) fn track_process_group(pid: u32) {
        install_exit_hooks_once();

        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };

        for slot in &TRACKED_PGIDS {
            let current = slot.load(Ordering::Relaxed);
            // Take an empty slot, or recycle one whose group no longer exists
            // (signal 0 = liveness probe) so long sessions don't exhaust slots.
            let free = current == 0 || (current > 0 && unsafe { libc::kill(-current, 0) } != 0);
            if free
                && slot
                    .compare_exchange(current, pgid, Ordering::SeqCst, Ordering::Relaxed)
                    .is_ok()
            {
                return;
            }
        }
    }

    pub(super) fn untrack_process_group(pid: u32) {
        let Ok(pgid) = i32::try_from(pid) else {
            return;
        };
        for slot in &TRACKED_PGIDS {
            if slot
                .compare_exchange(pgid, 0, Ordering::SeqCst, Ordering::Relaxed)
                .is_ok()
            {
                return;
            }
        }
    }

    /// SIGKILLs every registered process group. Async-signal-safe: touches only
    /// atomics and `kill(2)`.
    extern "C" fn kill_tracked_groups() {
        for slot in &TRACKED_PGIDS {
            let pgid = slot.load(Ordering::Relaxed);
            if pgid > 0 {
                unsafe {
                    libc::kill(-pgid, libc::SIGKILL);
                }
            }
        }
    }

    extern "C" fn terminating_signal_handler(_signal: libc::c_int) {
        kill_tracked_groups();
        unsafe {
            libc::_exit(0);
        }
    }

    fn install_exit_hooks_once() {
        if HOOKS_INSTALLED.swap(true, Ordering::SeqCst) {
            return;
        }
        unsafe {
            libc::atexit(kill_tracked_groups);
            for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
                libc::signal(
                    signal,
                    terminating_signal_handler as *const () as libc::sighandler_t,
                );
            }
        }
    }
}
