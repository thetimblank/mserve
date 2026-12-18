//! Request helpers the config file tests share.

use super::*;
use std::path::Path;

pub(super) fn managed_request(directory: &Path, file_name: &str) -> ManagedConfigFileRequest {
    ManagedConfigFileRequest {
        directory: directory.to_string_lossy().to_string(),
        file_name: file_name.to_string(),
    }
}

pub(super) fn read_saved(directory: &Path, file_name: &str) -> String {
    std::fs::read_to_string(directory.join(file_name)).unwrap()
}
