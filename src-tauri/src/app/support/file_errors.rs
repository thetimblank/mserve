//! Plain-language messages for config files mserve could not read or write.
//!
//! A raw `io::Error` reads like "Access is denied. (os error 5)", which tells a
//! user neither why nor what to do. The causes users actually hit (no
//! permission, or another program holding the file) get an explanation and a
//! next step; anything rarer keeps the OS text so it can still be diagnosed.

use std::io;

/// Windows refuses to open a file another program holds open without sharing
/// it (`ERROR_SHARING_VIOLATION`), or that has a byte range locked
/// (`ERROR_LOCK_VIOLATION`). Typical holders: an editor, a backup tool, an
/// antivirus scan, OneDrive syncing. Unix locks are advisory, so there only
/// `EBUSY` can show up.
fn is_locked_by_another_program(err: &io::Error) -> bool {
    #[cfg(windows)]
    {
        const ERROR_SHARING_VIOLATION: i32 = 32;
        const ERROR_LOCK_VIOLATION: i32 = 33;
        if matches!(
            err.raw_os_error(),
            Some(ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
        ) {
            return true;
        }
    }
    err.kind() == io::ErrorKind::ResourceBusy
}

const LOCKED_HINT: &str = "Close the program using it (such as a text editor, a backup tool, \
     an antivirus scan or OneDrive syncing), then try again.";

#[cfg(windows)]
const READ_PERMISSION_HINT: &str = "Check that your Windows account can open files in the server \
     folder. If the server is inside a protected folder such as Program Files, move it somewhere \
     else.";
#[cfg(not(windows))]
const READ_PERMISSION_HINT: &str = "Check that your user account owns the server folder. If it was \
     created with sudo or by a Docker container, give your user ownership of it (for example with \
     chown).";

#[cfg(windows)]
const WRITE_PERMISSION_HINT: &str = "Check that the file isn't marked read-only (right-click it, \
     then Properties) and that the server isn't inside a protected folder such as Program Files.";
#[cfg(not(windows))]
const WRITE_PERMISSION_HINT: &str = "Check that the file isn't read-only and that your user \
     account owns it. If it was created with sudo or by a Docker container, give your user \
     ownership of it (for example with chown).";

/// Why `file_name` could not be read, and what to do about it.
pub(in crate::app) fn file_read_error(file_name: &str, err: &io::Error) -> String {
    if is_locked_by_another_program(err) {
        return format!(
            "{file_name} is in use by another program, so mserve could not open it. {LOCKED_HINT}"
        );
    }
    if err.kind() == io::ErrorKind::PermissionDenied {
        return format!(
            "mserve doesn't have permission to open {file_name}. {READ_PERMISSION_HINT}"
        );
    }
    format!("Could not read {file_name} ({err}).")
}

/// Why `file_name` could not be saved, and what to do about it. Only the
/// locked and permission cases claim the file is unchanged: both fail when the
/// file is opened, before anything is written.
pub(in crate::app) fn file_write_error(file_name: &str, err: &io::Error) -> String {
    if is_locked_by_another_program(err) {
        return format!(
            "{file_name} is in use by another program, so mserve left it unchanged. {LOCKED_HINT}"
        );
    }
    if err.kind() == io::ErrorKind::PermissionDenied {
        return format!(
            "mserve doesn't have permission to change {file_name}, so it was left unchanged. {WRITE_PERMISSION_HINT}"
        );
    }
    format!("Could not save {file_name} ({err}).")
}

/// A config file (other than `server.properties`, which has its own handling)
/// that isn't UTF-8 text, which is what the server reads these files as.
pub(in crate::app) fn not_utf8_text_error(file_name: &str) -> String {
    format!(
        "{file_name} contains characters that aren't saved as UTF-8 text, so mserve can't open it \
         here. Open it in a text editor and save it again with the encoding set to UTF-8."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_denied_explains_instead_of_showing_the_os_error() {
        let err = io::Error::from(io::ErrorKind::PermissionDenied);
        let read = file_read_error("server.properties", &err);
        let write = file_write_error("server.properties", &err);
        assert!(read.starts_with("mserve doesn't have permission to open server.properties."));
        assert!(write.starts_with(
            "mserve doesn't have permission to change server.properties, so it was left unchanged."
        ));
        assert!(!read.contains("os error") && !write.contains("os error"));
    }

    #[cfg(windows)]
    #[test]
    fn a_sharing_violation_is_reported_as_in_use() {
        for code in [32, 33] {
            let err = io::Error::from_raw_os_error(code);
            assert!(
                file_read_error("server.properties", &err)
                    .starts_with("server.properties is in use by another program")
            );
            assert!(file_write_error("server.properties", &err).starts_with(
                "server.properties is in use by another program, so mserve left it unchanged."
            ));
        }
    }

    #[test]
    fn a_busy_file_is_reported_as_in_use() {
        let err = io::Error::from(io::ErrorKind::ResourceBusy);
        assert!(
            file_write_error("ops.json", &err).starts_with("ops.json is in use by another program")
        );
    }

    #[test]
    fn other_errors_keep_the_os_detail() {
        let err = io::Error::other("disk on fire");
        assert_eq!(
            file_read_error("server.properties", &err),
            "Could not read server.properties (disk on fire)."
        );
        assert_eq!(
            file_write_error("server.properties", &err),
            "Could not save server.properties (disk on fire)."
        );
    }
}
