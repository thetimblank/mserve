//! Config editor loads and saves: encodings and the RCON keys mserve manages.

use super::test_support::{managed_request, read_saved};
use super::*;
use std::path::Path;

#[test]
fn the_editor_round_trips_a_latin1_server_properties() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server.properties");
    std::fs::write(&path, b"level-name=Caf\xe9\nmotd=x\n").unwrap();

    let read =
        read_managed_server_config_file(managed_request(dir.path(), "server.properties")).unwrap();
    assert_eq!(read.content, "level-name=Caf\u{e9}\nmotd=x\n");

    write_managed_server_config_file_blocking(
        ManagedConfigFileWritePayload {
            directory: dir.path().to_string_lossy().to_string(),
            file_name: "server.properties".to_string(),
            content: read.content.replace("motd=x", "motd=y"),
            loaded_content: None,
        },
        &Processes::default(),
        None,
    )
    .unwrap();
    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"level-name=Caf\xe9\nmotd=y\n"
    );
}

#[test]
fn the_editor_refuses_a_utf16_server_properties() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        dir.path().join("server.properties"),
        [0xFF, 0xFE, b'a', 0, b'=', 0, b'1', 0],
    )
    .unwrap();
    let err = read_managed_server_config_file(managed_request(dir.path(), "server.properties"))
        .unwrap_err();
    assert!(err.contains("UTF-16"), "{err}");
}

fn save_server_properties(directory: &Path, content: &str) -> ManagedConfigFileContent {
    save_loaded_server_properties(directory, None, content)
}

fn save_loaded_server_properties(
    directory: &Path,
    loaded: Option<&str>,
    content: &str,
) -> ManagedConfigFileContent {
    write_managed_server_config_file_blocking(
        ManagedConfigFileWritePayload {
            directory: directory.to_string_lossy().to_string(),
            file_name: "server.properties".to_string(),
            content: content.to_string(),
            loaded_content: loaded.map(str::to_string),
        },
        &Processes::default(),
        None,
    )
    .unwrap()
}

#[test]
fn the_editor_keeps_the_rcon_keys_mserve_forces_on_start_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let provisioned = "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=x\n";

    for (edited, kept) in [
        (
            "enable-rcon=false\nbroadcast-rcon-to-ops=false\nmotd=y\n",
            "enable-rcon=true",
        ),
        (
            "enable-rcon=true\nbroadcast-rcon-to-ops=true\nmotd=y\n",
            "broadcast-rcon-to-ops=false",
        ),
        // A repeated key: Minecraft reads the last one.
        (
            "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\nenable-rcon=false\n",
            "enable-rcon=true",
        ),
    ] {
        std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();
        let saved = save_server_properties(dir.path(), edited);

        let warning = saved.warning.unwrap();
        assert!(warning.contains(kept), "{warning}");
        assert!(warning.contains("mserve manages RCON"), "{warning}");
        // The other edit is saved, the managed keys keep mserve's values,
        // and the editor gets back exactly what was written.
        let on_disk = read_saved(dir.path(), "server.properties");
        assert_eq!(saved.content, on_disk);
        assert!(on_disk.contains("motd=y"), "{on_disk}");
        assert!(!on_disk.contains("enable-rcon=false"), "{on_disk}");
        assert!(!on_disk.contains("broadcast-rcon-to-ops=true"), "{on_disk}");
    }

    // A key the save drops is put back.
    std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();
    let saved = save_server_properties(dir.path(), "broadcast-rcon-to-ops=false\nmotd=y\n");
    assert!(saved.warning.is_some());
    assert_eq!(
        read_saved(dir.path(), "server.properties"),
        "broadcast-rcon-to-ops=false\nmotd=y\nenable-rcon=true\n"
    );

    // Leaving them alone saves without a warning.
    let saved = save_server_properties(
        dir.path(),
        "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=z\n",
    );
    assert_eq!(saved.warning, None);
}

#[test]
fn a_save_keeps_the_rcon_port_and_password_set_since_the_editor_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let provisioned = "enable-rcon=true\nrcon.port=25580\nrcon.password=new\nmotd=x\n";

    for (loaded, edited) in [
        // Loaded before the first start: no port or password yet.
        ("motd=x\n", "enable-rcon=true\nmotd=y\n"),
        // Loaded with values a later start replaced.
        (
            "enable-rcon=true\nrcon.port=25575\nrcon.password=old\nmotd=x\n",
            "enable-rcon=true\nrcon.port=25575\nrcon.password=old\nmotd=y\n",
        ),
    ] {
        std::fs::write(dir.path().join("server.properties"), provisioned).unwrap();

        let saved = save_loaded_server_properties(dir.path(), Some(loaded), edited);

        let on_disk = read_saved(dir.path(), "server.properties");
        assert_eq!(saved.content, on_disk);
        for line in ["rcon.port=25580", "rcon.password=new", "motd=y"] {
            assert!(on_disk.lines().any(|found| found == line), "{on_disk}");
        }
        assert!(!on_disk.contains("old"), "{on_disk}");
    }
}

#[test]
fn a_save_writes_an_rcon_port_or_password_the_user_edited() {
    let dir = tempfile::tempdir().unwrap();
    let loaded = "enable-rcon=true\nrcon.port=25575\nrcon.password=old\n";
    std::fs::write(dir.path().join("server.properties"), loaded).unwrap();

    let edited = "enable-rcon=true\nrcon.port=25599\nrcon.password=mine\n";
    save_loaded_server_properties(dir.path(), Some(loaded), edited);

    assert_eq!(read_saved(dir.path(), "server.properties"), edited);
}

#[test]
fn a_save_keeps_what_changed_on_disk_since_the_editor_loaded() {
    // BUG-088: a start moved the port, and the server rewrote the file.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server.properties");
    std::fs::write(dir.path().join("mserve.json"), r#"{"rcon_enabled": false}"#).unwrap();
    std::fs::write(
        &path,
        b"#Minecraft\r\nmotd=Caf\xe9 \r\nserver-port=25566\r\npvp=true\r\nadded=1\r\n",
    )
    .unwrap();

    // The editor sorts the keys and drops comments in the text it sends.
    let saved = save_loaded_server_properties(
        dir.path(),
        Some("#Old\nmotd=Caf\u{e9} \nserver-port=25565\npvp=true\n"),
        "motd=Caf\u{e9} \npvp=false\nserver-port=25565\n",
    );

    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"#Minecraft\r\nmotd=Caf\xe9 \r\nserver-port=25566\r\npvp=false\r\nadded=1\r\n"
    );
    // The editor gets the file's values back.
    assert!(saved.content.contains("server-port=25566"));
}

#[test]
fn a_save_drops_a_utf8_bom() {
    // BUG-075: the server would not see the first key.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("server.properties");
    std::fs::write(&path, b"\xEF\xBB\xBFserver-port=25570\nmotd=Caf\xc3\xa9\n").unwrap();
    let read =
        read_managed_server_config_file(managed_request(dir.path(), "server.properties")).unwrap();
    assert_eq!(read.content, "server-port=25570\nmotd=Caf\u{e9}\n");

    let edited = read.content.replace("25570", "25571");
    save_loaded_server_properties(dir.path(), Some(&read.content), &edited);

    assert_eq!(
        std::fs::read(&path).unwrap(),
        b"server-port=25571\nmotd=Caf\xc3\xa9\n"
    );
}

#[test]
fn the_editor_saves_a_file_mserve_has_not_provisioned_yet() {
    let dir = tempfile::tempdir().unwrap();
    // An imported server that was never started by mserve.
    let imported = "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=x\n";
    std::fs::write(dir.path().join("server.properties"), imported).unwrap();

    let saved = save_server_properties(
        dir.path(),
        "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=y\n",
    );
    assert_eq!(saved.warning, None);
    // Moving a key to the value mserve sets anyway is fine too.
    let saved = save_server_properties(
        dir.path(),
        "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\n",
    );
    assert_eq!(saved.warning, None);
    assert_eq!(
        read_saved(dir.path(), "server.properties"),
        "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=y\n"
    );
}

#[test]
fn with_rcon_turned_off_the_rcon_keys_save_as_edited() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mserve.json"), r#"{"rcon_enabled": false}"#).unwrap();
    std::fs::write(
        dir.path().join("server.properties"),
        "enable-rcon=true\nbroadcast-rcon-to-ops=false\nmotd=x\n",
    )
    .unwrap();

    let edited = "enable-rcon=false\nbroadcast-rcon-to-ops=true\nmotd=x\n";
    let saved = save_server_properties(dir.path(), edited);
    assert_eq!(saved.warning, None);
    assert_eq!(read_saved(dir.path(), "server.properties"), edited);

    super::property_updates::apply_server_properties_blocking(
        ApplyServerPropertiesPayload {
            directory: dir.path().to_string_lossy().to_string(),
            updates: vec![PropertyUpdate {
                key: "broadcast-rcon-to-ops".to_string(),
                value: "true".to_string(),
            }],
        },
        &Processes::default(),
        None,
    )
    .unwrap();
}

#[test]
fn the_editor_explains_a_non_utf8_yaml_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("bukkit.yml"), b"name: Caf\xe9\n").unwrap();
    let err =
        read_managed_server_config_file(managed_request(dir.path(), "bukkit.yml")).unwrap_err();
    assert!(err.starts_with("bukkit.yml contains characters"), "{err}");
}
