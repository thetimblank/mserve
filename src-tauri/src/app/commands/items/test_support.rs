//! File helpers the upload and replace tests share.

use std::fs;
use std::path::Path;

pub(super) fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}
