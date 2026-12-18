//! The wizard's temporary server-jar downloads (`scratch_dir("jar-downloads")`):
//! checking a jar is still intact, deleting one, and the age-based sweep that
//! keeps abandoned downloads from piling up.

use super::download::{Checksum, file_matches_checksum, scratch_dir};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Name of the scratch folder the wizard downloads jars into.
pub(in crate::app) const JAR_DOWNLOADS_DIR: &str = "jar-downloads";

/// Downloads untouched for this long are deleted at app start.
const STALE_AFTER: Duration = Duration::from_secs(24 * 60 * 60);

/// `path` as a canonical file directly inside `dir`, or `None` when it is
/// missing, is not a file, or lies anywhere else (the traversal guard: the
/// frontend must not be able to point these commands at arbitrary files).
fn file_in_dir(dir: &Path, path: &str) -> Option<PathBuf> {
    let file = dunce::canonicalize(path.trim()).ok()?;
    let dir = dunce::canonicalize(dir).ok()?;
    (file.is_file() && file.parent() == Some(dir.as_path())).then_some(file)
}

/// True when the downloaded jar still exists, is not empty and, when a hash is
/// known, still matches it.
pub(in crate::app) fn is_downloaded_jar_intact(
    path: &str,
    checksum: Option<&Checksum>,
) -> Result<bool, String> {
    let dir = scratch_dir(JAR_DOWNLOADS_DIR)?;
    verify_in_dir(&dir, path, checksum)
}

fn verify_in_dir(dir: &Path, path: &str, checksum: Option<&Checksum>) -> Result<bool, String> {
    let Some(file) = file_in_dir(dir, path) else {
        return Ok(false);
    };
    let non_empty = fs::metadata(&file).is_ok_and(|meta| meta.len() > 0);
    if !non_empty {
        return Ok(false);
    }
    match checksum {
        Some(checksum) => file_matches_checksum(&file, checksum),
        None => Ok(true),
    }
}

/// Deletes one downloaded jar. Harmless by design: a file that is already gone,
/// outside the downloads folder or locked is logged and left alone.
pub(in crate::app) fn discard_downloaded_jar(path: &str) {
    let dir = match scratch_dir(JAR_DOWNLOADS_DIR) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("[JarDownloads] Could not open the downloads folder: {err}");
            return;
        }
    };
    discard_in_dir(&dir, path);
}

fn discard_in_dir(dir: &Path, path: &str) {
    let Some(file) = file_in_dir(dir, path) else {
        return;
    };
    if let Err(err) = fs::remove_file(&file) {
        eprintln!("[JarDownloads] Could not delete {}: {err}", file.display());
    }
}

/// Deletes the files in `dir` last modified more than `max_age` before `now`
/// and returns how many went. A file that can't be inspected or deleted is
/// logged and skipped, so the sweep never fails as a whole.
fn sweep_older_than(dir: &Path, max_age: Duration, now: SystemTime) -> usize {
    let Ok(entries) = fs::read_dir(dir) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else { continue };
        if !meta.is_file() {
            continue;
        }
        let age = meta
            .modified()
            .ok()
            .and_then(|modified| now.duration_since(modified).ok());
        if age.is_none_or(|age| age <= max_age) {
            continue;
        }
        match fs::remove_file(&path) {
            Ok(()) => removed += 1,
            Err(err) => eprintln!("[JarDownloads] Could not delete {}: {err}", path.display()),
        }
    }
    removed
}

/// Deletes downloads older than 24 hours. Blocking file work: call it off the
/// main thread (app start spawns a thread for it).
pub(in crate::app) fn sweep_stale_jar_downloads() {
    let dir = match scratch_dir(JAR_DOWNLOADS_DIR) {
        Ok(dir) => dir,
        Err(err) => {
            eprintln!("[JarDownloads] Could not open the downloads folder: {err}");
            return;
        }
    };
    sweep_older_than(&dir, STALE_AFTER, SystemTime::now());
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mserve-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_aged(path: &Path, age: Duration) {
        fs::write(path, b"jar").unwrap();
        let file = fs::File::options().write(true).open(path).unwrap();
        file.set_modified(SystemTime::now() - age).unwrap();
    }

    #[test]
    fn sweep_removes_only_files_older_than_the_limit() {
        let dir = temp_dir("jar-sweep");
        let hour = Duration::from_secs(3600);
        write_aged(&dir.join("old.jar"), hour * 30);
        write_aged(&dir.join("partial.jar.part"), hour * 25);
        write_aged(&dir.join("fresh.jar"), hour);
        fs::create_dir(dir.join("nested")).unwrap();

        let removed = sweep_older_than(&dir, STALE_AFTER, SystemTime::now());

        assert_eq!(removed, 2);
        assert!(!dir.join("old.jar").exists());
        assert!(!dir.join("partial.jar.part").exists());
        assert!(dir.join("fresh.jar").exists());
        assert!(dir.join("nested").is_dir());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sweep_of_a_missing_folder_is_a_no_op() {
        let dir = temp_dir("jar-sweep-missing");
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(sweep_older_than(&dir, STALE_AFTER, SystemTime::now()), 0);
    }

    #[test]
    fn verify_checks_existence_content_and_location() {
        let dir = temp_dir("jar-verify");
        let other = temp_dir("jar-verify-other");
        let jar = dir.join("paper.jar");
        fs::write(&jar, b"abc").unwrap();
        let jar_path = jar.to_string_lossy().to_string();
        let sha1 = "a9993e364706816aba3e25717850c26c9cd0d89d".to_string();

        assert!(verify_in_dir(&dir, &jar_path, None).unwrap());
        assert!(verify_in_dir(&dir, &jar_path, Some(&Checksum::Sha1(sha1))).unwrap());
        assert!(!verify_in_dir(&dir, &jar_path, Some(&Checksum::Sha1("00".into()))).unwrap());

        // Gone, empty, or outside the downloads folder: not reusable.
        assert!(!verify_in_dir(&dir, &dir.join("gone.jar").to_string_lossy(), None).unwrap());
        fs::write(dir.join("empty.jar"), b"").unwrap();
        assert!(!verify_in_dir(&dir, &dir.join("empty.jar").to_string_lossy(), None).unwrap());
        assert!(!verify_in_dir(&other, &jar_path, None).unwrap());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
    }

    #[test]
    fn discard_deletes_only_files_inside_the_downloads_folder() {
        let dir = temp_dir("jar-discard");
        let other = temp_dir("jar-discard-other");
        let inside = dir.join("a.jar");
        let outside = other.join("b.jar");
        fs::write(&inside, b"x").unwrap();
        fs::write(&outside, b"x").unwrap();

        discard_in_dir(&dir, &outside.to_string_lossy());
        assert!(outside.exists());
        discard_in_dir(&dir, &inside.to_string_lossy());
        assert!(!inside.exists());
        // Already gone: harmless.
        discard_in_dir(&dir, &inside.to_string_lossy());

        let _ = fs::remove_dir_all(&dir);
        let _ = fs::remove_dir_all(&other);
    }
}
