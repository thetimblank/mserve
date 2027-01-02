//! A named event, which Windows keeps per user session.

use std::ptr::null_mut;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Threading::{
    CreateEventW, EVENT_MODIFY_STATE, INFINITE, OpenEventW, SetEvent, WaitForSingleObject,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{ASFW_ANY, AllowSetForegroundWindow};

/// Lets a normal launch signal an mserve that runs as administrator, which Windows
/// denies by default. All it can do there is bring the window forward.
const ACCESS: &str = "D:(A;;GA;;;WD)S:(ML;;NW;;;ME)";

/// The event. Null if Windows couldn't make one: mserve then starts unguarded.
pub(super) struct Lock(HANDLE);

// SAFETY: an event handle can be used and closed from any thread.
unsafe impl Send for Lock {}

impl Drop for Lock {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

impl Lock {
    pub(super) fn wait_for_launch(&self) {
        while self.0.is_null() {
            std::thread::park();
        }
        unsafe { WaitForSingleObject(self.0, INFINITE) };
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn event_name(identifier: &str) -> Vec<u16> {
    wide(&format!("Local\\{identifier}.running"))
}

pub(super) fn claim(identifier: &str) -> Option<Lock> {
    unsafe {
        let mut access = null_mut();
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide(ACCESS).as_ptr(),
            SDDL_REVISION_1,
            &mut access,
            null_mut(),
        );
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: access,
            bInheritHandle: 0,
        };
        // Resets itself once a wait has seen it.
        let event = CreateEventW(&attributes, 0, 0, event_name(identifier).as_ptr());
        let error = GetLastError();
        LocalFree(access);
        let lock = Lock(event);
        let taken = if event.is_null() {
            error == ERROR_ACCESS_DENIED
        } else {
            error == ERROR_ALREADY_EXISTS
        };
        (!taken).then_some(lock)
    }
}

pub(super) fn signal_running(identifier: &str) {
    unsafe {
        // Only the program the user just opened may bring a window forward. This
        // passes that on.
        AllowSetForegroundWindow(ASFW_ANY);
        let event = OpenEventW(EVENT_MODIFY_STATE, 0, event_name(identifier).as_ptr());
        if !event.is_null() {
            SetEvent(event);
            CloseHandle(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made without `ACCESS` an administrator's event looks like this one.
    #[test]
    fn an_event_this_user_may_not_open_counts_as_running() {
        let identifier = format!("com.mserve.test.denied.{}", std::process::id());
        let event = unsafe {
            let mut nobody = null_mut();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide("D:").as_ptr(),
                SDDL_REVISION_1,
                &mut nobody,
                null_mut(),
            );
            let attributes = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: nobody,
                bInheritHandle: 0,
            };
            let event = CreateEventW(&attributes, 0, 0, event_name(&identifier).as_ptr());
            LocalFree(nobody);
            Lock(event)
        };
        assert!(!event.0.is_null());
        assert_eq!(
            unsafe { OpenEventW(EVENT_MODIFY_STATE, 0, event_name(&identifier).as_ptr()) },
            null_mut()
        );
        assert!(claim(&identifier).is_none());
        drop(event);
        assert!(claim(&identifier).is_some());
    }
}
