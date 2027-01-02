//! A save from an editor whose file changed on disk since it was loaded (by the
//! server, another program or another save). server.properties merges key by key
//! instead (`merge_edited_properties`).

use super::player_lists::merge_edited_rows;
use crate::app::support::{PlayerList, file_read_error, keep_as_backup};
use std::borrow::Cow;
use std::fs;
use std::io;
use std::path::Path;

/// The text without what an editor may change by itself: a BOM and the kind of
/// line breaks.
fn plain_text(text: &str) -> Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.contains('\r') {
        Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Keeps what changed in the file since the editor loaded it as `loaded`. In a
/// player list, only the user's row edits are applied to the file as it is now.
/// Any other file is kept as `<file>.bak`. Returns the text to write, and the
/// warning that names the backup. Fails when the backup can't be written, so
/// the caller must not write then.
pub(super) fn keep_disk_changes(
    file_path: &Path,
    file_name: &str,
    loaded: &str,
    content: String,
) -> Result<(String, Option<String>), String> {
    let bytes = match fs::read(file_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok((content, None)),
        Err(err) => return Err(file_read_error(file_name, &err)),
    };
    // Text that isn't UTF-8 can't be what the editor loaded.
    if let Ok(disk) = std::str::from_utf8(&bytes) {
        let disk = plain_text(disk);
        if disk.trim().is_empty() || disk == plain_text(loaded) || disk == plain_text(&content) {
            return Ok((content, None));
        }
        if let Some(merged) = PlayerList::from_file_name(file_name)
            .and_then(|list| merge_edited_rows(list, &disk, loaded, &content))
        {
            return Ok((merged, None));
        }
    }
    let backup = keep_as_backup(
        file_path.parent().unwrap_or(Path::new(".")),
        file_name,
        &bytes,
    )
    .map_err(|err| {
        format!(
            "{file_name} changed on disk after you opened it, and mserve could not keep that version as {file_name}.bak ({err}). Your edit was not saved."
        )
    })?;
    Ok((
        content,
        Some(format!(
            "{file_name} changed on disk after you opened it. That version was kept as {backup}, and your edit was saved."
        )),
    ))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::read_saved;
    use super::super::{
        ManagedConfigFileContent, ManagedConfigFileWritePayload, Processes,
        write_managed_server_config_file_blocking,
    };
    use crate::app::support::parse_rows;
    use std::path::Path;

    const TEXT_FILES: [&str; 6] = [
        "velocity.toml",
        "bukkit.yml",
        "spigot.yml",
        "commands.yml",
        "help.yml",
        "config.yml",
    ];
    const PLAYER_LISTS: [&str; 3] = ["whitelist.json", "ops.json", "banned-players.json"];

    const NOTCH: &str = r#"{"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5","name":"Notch"}"#;
    const JEB: &str = r#"{"uuid":"853c80ef-3c37-49fd-aa49-938b674adae6","name":"jeb_"}"#;
    const ALEX: &str = r#"{"uuid":"ec561538-f3fd-461d-aff5-086b22154bce","name":"Alex"}"#;

    fn save(
        directory: &Path,
        file_name: &str,
        loaded: Option<&str>,
        content: &str,
    ) -> Result<ManagedConfigFileContent, String> {
        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                file_name: file_name.to_string(),
                content: content.to_string(),
                loaded_content: loaded.map(str::to_string),
            },
            &Processes::default(),
            None,
        )
    }

    fn list(rows: &[&str]) -> String {
        format!("[{}]", rows.join(","))
    }

    fn names(text: &str) -> Vec<String> {
        parse_rows(text)
            .unwrap()
            .iter()
            .map(|row| row["name"].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_file_changed_on_disk_since_it_was_loaded_is_kept_as_a_backup() {
        // BUG-125
        for file_name in TEXT_FILES {
            let dir = tempfile::tempdir().unwrap();
            let backup = format!("{file_name}.bak");
            std::fs::write(dir.path().join(file_name), "theirs\r\n").unwrap();

            let saved = save(dir.path(), file_name, Some("loaded\n"), "mine\n").unwrap();

            let warning = saved.warning.unwrap();
            assert!(warning.contains(&backup), "{warning}");
            assert!(!warning.contains('\u{2014}'), "{warning}");
            assert_eq!(saved.content, "mine\n");
            assert_eq!(read_saved(dir.path(), file_name), "mine\n");
            assert_eq!(read_saved(dir.path(), &backup), "theirs\r\n");

            // The next auto-save neither warns nor replaces the backup with the
            // user's own earlier text, also when it repeats one that was written.
            for (loaded, content) in [("mine\n", "mine 2\n"), ("mine\n", "mine 2\n")] {
                let saved = save(dir.path(), file_name, Some(loaded), content).unwrap();
                assert_eq!(saved.warning, None);
            }
            assert_eq!(read_saved(dir.path(), file_name), "mine 2\n");
            assert_eq!(read_saved(dir.path(), &backup), "theirs\r\n");
        }
    }

    #[test]
    fn a_save_with_nothing_to_keep_writes_no_backup() {
        // BUG-125
        for (disk, loaded) in [
            (Some("loaded: 1\n"), Some("loaded: 1\n")),
            // Only the line breaks or a BOM differ.
            (Some("loaded: 1\r\n"), Some("loaded: 1\n")),
            (Some("loaded: 1\n"), Some("loaded: 1\r\n")),
            (Some("\u{feff}loaded: 1\n"), Some("loaded: 1\n")),
            (Some("loaded: 1\n"), Some("\u{feff}loaded: 1\r\n")),
            // Nothing in the file, no file, or a caller that didn't say what it loaded.
            (Some("\n"), Some("loaded: 1\n")),
            (None, Some("loaded: 1\n")),
            (Some("theirs: 1\n"), None),
        ] {
            let dir = tempfile::tempdir().unwrap();
            if let Some(disk) = disk {
                std::fs::write(dir.path().join("bukkit.yml"), disk).unwrap();
            }

            let saved = save(dir.path(), "bukkit.yml", loaded, "mine: 1\n").unwrap();

            assert_eq!(saved.warning, None, "{disk:?} {loaded:?}");
            assert_eq!(read_saved(dir.path(), "bukkit.yml"), "mine: 1\n");
            assert!(!dir.path().join("bukkit.yml.bak").exists());
        }
    }

    #[test]
    fn a_changed_file_that_is_not_utf8_is_kept_byte_for_byte() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("bukkit.yml"), b"name: Caf\xe9\n").unwrap();

        let saved = save(dir.path(), "bukkit.yml", Some("name: x\n"), "name: y\n").unwrap();

        assert!(saved.warning.is_some());
        assert_eq!(
            std::fs::read(dir.path().join("bukkit.yml.bak")).unwrap(),
            b"name: Caf\xe9\n"
        );
    }

    #[test]
    fn a_save_is_refused_when_the_disk_version_cannot_be_kept() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("velocity.toml"), "theirs\n").unwrap();
        // A folder in the backup's place can't be replaced by a file.
        std::fs::create_dir(dir.path().join("velocity.toml.bak")).unwrap();

        let err = save(dir.path(), "velocity.toml", Some("loaded\n"), "mine\n").unwrap_err();

        assert!(err.contains("not saved"), "{err}");
        assert_eq!(read_saved(dir.path(), "velocity.toml"), "theirs\n");
    }

    #[test]
    fn a_player_list_save_keeps_the_rows_changed_on_disk_since_it_was_loaded() {
        // BUG-125
        for file_name in PLAYER_LISTS {
            let dir = tempfile::tempdir().unwrap();
            // Alex was added in game while the editor was open.
            std::fs::write(dir.path().join(file_name), list(&[NOTCH, ALEX])).unwrap();

            // The user added Jeb and removed Notch.
            let first = list(&[JEB]);
            let saved = save(dir.path(), file_name, Some(&list(&[NOTCH])), &first).unwrap();

            assert_eq!(saved.warning, None);
            assert_eq!(names(&saved.content), ["Alex", "jeb_"], "{file_name}");
            assert_eq!(read_saved(dir.path(), file_name), saved.content);
            assert!(!dir.path().join(format!("{file_name}.bak")).exists());

            // Edited again while that save ran: the editor compares with what it
            // sent, which doesn't have Alex.
            let saved = save(dir.path(), file_name, Some(&first), &list(&[JEB, NOTCH])).unwrap();
            assert_eq!(names(&saved.content), ["Alex", "jeb_", "Notch"]);
        }
    }

    #[test]
    fn a_changed_player_list_that_is_not_a_list_is_kept_as_a_backup() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("whitelist.json"), "{ not a list").unwrap();

        let saved = save(dir.path(), "whitelist.json", Some("[]"), &list(&[NOTCH])).unwrap();

        assert!(saved.warning.unwrap().contains("whitelist.json.bak"));
        assert_eq!(read_saved(dir.path(), "whitelist.json"), list(&[NOTCH]));
        assert_eq!(read_saved(dir.path(), "whitelist.json.bak"), "{ not a list");
    }
}
