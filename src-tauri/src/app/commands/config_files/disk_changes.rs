//! A save of a file that changed since it was loaded: on disk (by the server,
//! another program or another save), or in the version staged for the next start.
//! server.properties merges key by key instead (`merge_edited_properties`).

use super::player_lists::merge_edited_rows;
use crate::app::support::{
    PendingFile, PlayerList, file_read_error, keep_as_backup, read_user_config_file,
};
use std::borrow::Cow;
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

/// Whether writing `content` over `current` would lose a change: one made since
/// `loaded` was read, that `content` doesn't have either.
fn has_other_change(current: &str, loaded: &str, content: &str) -> bool {
    let current = plain_text(current);
    !current.trim().is_empty() && current != plain_text(loaded) && current != plain_text(content)
}

/// Keeps what changed in the file since the caller loaded it as `loaded` (`None`
/// when it didn't say: nothing is compared). In a player list, only the user's
/// row edits are applied to the file as it is now. Any other file is kept as
/// `<file>.bak`. Returns the text to write, and the warning that names the
/// backup. Fails when the backup can't be written, so the caller must not write
/// then.
pub(in crate::app::commands) fn keep_disk_changes(
    directory: &Path,
    file_name: &str,
    loaded: Option<&str>,
    content: String,
) -> Result<(String, Option<String>), String> {
    let Some(loaded) = loaded else {
        return Ok((content, None));
    };
    let bytes = match read_user_config_file(directory, file_name) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok((content, None)),
        Err(err) => return Err(file_read_error(file_name, &err)),
    };
    // Text that isn't UTF-8 can't be what the editor loaded.
    if let Ok(disk) = std::str::from_utf8(&bytes) {
        if !has_other_change(disk, loaded, &content) {
            return Ok((content, None));
        }
        if let Some(merged) = PlayerList::from_file_name(file_name)
            .and_then(|list| merge_edited_rows(list, &plain_text(disk), loaded, &content))
        {
            return Ok((merged, None));
        }
    }
    let backup = keep_as_backup(directory, file_name, &bytes).map_err(|err| {
        format!(
            "{file_name} changed on disk after mserve read it, and mserve could not keep that version as {file_name}.bak ({err}). Your change was not saved."
        )
    })?;
    Ok((
        content,
        Some(format!(
            "{file_name} changed on disk after mserve read it. That version was kept as {backup}, and your change was saved."
        )),
    ))
}

/// The same for a whole file already staged for the next start (`staged`), before
/// `content` replaces it or, as the file's own text, drops it. Returns the warning.
pub(super) fn keep_staged_change(
    directory: &Path,
    file_name: &str,
    staged: Option<&PendingFile>,
    loaded: Option<&str>,
    content: &str,
) -> Result<Option<String>, String> {
    let (
        Some(PendingFile::Text {
            content: staged, ..
        }),
        Some(loaded),
    ) = (staged, loaded)
    else {
        return Ok(None);
    };
    if !has_other_change(staged, loaded, content) {
        return Ok(None);
    }
    let backup = keep_as_backup(directory, file_name, staged.as_bytes()).map_err(|err| {
        format!(
            "Another change to {file_name} was already waiting for the next start, and mserve could not keep it as {file_name}.bak ({err}). Your change was not saved."
        )
    })?;
    Ok(Some(format!(
        "Another change to {file_name} was already waiting for the next start. That version was kept as {backup}, and your change was saved instead."
    )))
}

#[cfg(test)]
mod tests {
    use super::super::test_support::read_saved;
    use super::super::{
        ManagedConfigFileContent, ManagedConfigFileWritePayload, Processes,
        write_managed_server_config_file_blocking,
    };
    use crate::app::commands::new_runtime;
    use crate::app::support::{
        PendingFile, apply_pending_settings, parse_rows, read_pending_settings, server_key,
    };
    use crate::app::{LifecycleState, RuntimeServerConfig};
    use std::collections::HashMap;
    use std::path::Path;
    use std::sync::{Arc, Mutex};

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
        save_to(directory, file_name, loaded, content, &Processes::default())
    }

    fn save_to(
        directory: &Path,
        file_name: &str,
        loaded: Option<&str>,
        content: &str,
        processes: &Processes,
    ) -> Result<ManagedConfigFileContent, String> {
        write_managed_server_config_file_blocking(
            ManagedConfigFileWritePayload {
                directory: directory.to_string_lossy().to_string(),
                file_name: file_name.to_string(),
                content: content.to_string(),
                loaded_content: loaded.map(str::to_string),
            },
            processes,
            None,
        )
    }

    /// Runtimes with the server in `directory` online, so its saves are staged.
    fn online(directory: &Path) -> Processes {
        let directory = directory.to_string_lossy().to_string();
        let key = server_key(&directory);
        let runtime = new_runtime(
            directory,
            &key,
            &RuntimeServerConfig::default(),
            "127.0.0.1".to_string(),
            25565,
            1,
            LifecycleState::Online,
        );
        Arc::new(Mutex::new(HashMap::from([(key, runtime)])))
    }

    fn staged_text(directory: &Path, file_name: &str) -> Option<String> {
        match read_pending_settings(directory)
            .unwrap()
            .files
            .remove(file_name)
        {
            Some(PendingFile::Text { content, .. }) => Some(content),
            _ => None,
        }
    }

    /// The contents of every backup of the file, sorted.
    fn backups(directory: &Path, file_name: &str) -> Vec<String> {
        let mut kept: Vec<String> = std::fs::read_dir(directory)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(file_name) && name.ends_with(".bak"))
            .map(|name| read_saved(directory, &name))
            .collect();
        kept.sort();
        kept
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

    #[test]
    fn a_change_staged_since_the_editor_loaded_is_kept_as_a_backup() {
        // BUG-137
        for file_name in TEXT_FILES {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join(file_name), "disk\n").unwrap();
            let running = online(dir.path());
            let save = |loaded, content| {
                save_to(dir.path(), file_name, Some(loaded), content, &running).unwrap()
            };
            // A network change, staged while the editor was open.
            assert_eq!(save("disk\n", "network\n").warning, None);

            let warning = save("disk\n", "mine\n").warning.unwrap();
            assert!(warning.contains(&format!("{file_name}.bak")), "{warning}");
            assert!(!warning.contains('\u{2014}'), "{warning}");
            // The next auto-saves have nothing to keep, nor has a repeated one or
            // one from an editor that only differs in its line breaks.
            for loaded in ["mine\n", "mine\n", "mine 2\r\n"] {
                assert_eq!(save(loaded, "mine 2\n").warning, None);
            }

            assert_eq!(
                staged_text(dir.path(), file_name).as_deref(),
                Some("mine 2\n")
            );
            assert_eq!(backups(dir.path(), file_name), ["network\n"], "{file_name}");
        }
    }

    #[test]
    fn going_back_to_the_file_keeps_a_change_staged_since_the_editor_loaded() {
        // BUG-137: this drops the staged entry instead of replacing it.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("velocity.toml"), "disk\n").unwrap();
        let running = online(dir.path());
        let save = |loaded, content| {
            save_to(dir.path(), "velocity.toml", Some(loaded), content, &running).unwrap()
        };
        save("disk\n", "mine\n");
        save("mine\n", "network\n");

        let saved = save("mine\n", "disk\n");

        assert!(!saved.staged);
        assert!(saved.warning.unwrap().contains("velocity.toml.bak"));
        assert_eq!(staged_text(dir.path(), "velocity.toml"), None);
        assert_eq!(backups(dir.path(), "velocity.toml"), ["network\n"]);
    }

    #[test]
    fn a_start_does_not_replace_the_backup_of_a_staged_change() {
        // BUG-137: the server changed the file too, so the start keeps a second version.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("velocity.toml");
        std::fs::write(&path, "disk\n").unwrap();
        let running = online(dir.path());
        for content in ["network\n", "mine\n"] {
            save_to(
                dir.path(),
                "velocity.toml",
                Some("disk\n"),
                content,
                &running,
            )
            .unwrap();
        }
        std::fs::write(&path, "server\n").unwrap();

        apply_pending_settings(dir.path());

        assert_eq!(read_saved(dir.path(), "velocity.toml"), "mine\n");
        assert_eq!(
            backups(dir.path(), "velocity.toml"),
            ["network\n", "server\n"]
        );
    }

    #[test]
    fn a_staged_save_is_refused_when_the_other_version_cannot_be_kept() {
        // BUG-137
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("velocity.toml"), "disk\n").unwrap();
        std::fs::create_dir(dir.path().join("velocity.toml.bak")).unwrap();
        let running = online(dir.path());
        let save = |content| {
            save_to(
                dir.path(),
                "velocity.toml",
                Some("disk\n"),
                content,
                &running,
            )
        };
        save("network\n").unwrap();

        let err = save("mine\n").unwrap_err();

        assert!(err.contains("not saved"), "{err}");
        assert_eq!(
            staged_text(dir.path(), "velocity.toml").as_deref(),
            Some("network\n")
        );
    }
}
