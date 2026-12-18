//! Uploading worlds and other items, end to end.

use super::test_support::read;
use super::world_zip::UNRECOGNIZED_WORLD_ZIP;
use super::*;
use crate::app::support::list_worlds;
use crate::app::support::testkit::write_server;
use crate::app::{UploadItemPayload, UploadPreview};
use std::fs;
use std::path::Path;
use zip::write::SimpleFileOptions;

fn write_zip(path: &Path, entries: &[(&str, &str)]) {
    use std::io::Write;
    let mut writer = zip::ZipWriter::new(fs::File::create(path).unwrap());
    for (name, contents) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(contents.as_bytes()).unwrap();
    }
    writer.finish().unwrap();
}

/// Uploads `entries`, zipped as `zip_name`, as a world into a fresh server
/// directory and returns that directory.
fn upload_world_zip(zip_name: &str, entries: &[(&str, &str)]) -> tempfile::TempDir {
    let server = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join(zip_name);
    write_zip(&archive, entries);
    upload_server_item_blocking(&UploadItemPayload {
        directory: server.path().to_string_lossy().to_string(),
        item_type: "world".to_string(),
        source_path: archive.to_string_lossy().to_string(),
    })
    .unwrap();
    server
}

pub(super) fn entry_names(directory: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    names
}

#[test]
fn a_world_is_uploaded_into_the_world_container() {
    // BUG-047
    let server = tempfile::tempdir().unwrap();
    write_server(server.path(), "paper", "1.21.4", &["--universe", "worlds"]);
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("survival.zip");
    write_zip(&archive, &[("level.dat", "nbt")]);

    upload_server_item_blocking(&UploadItemPayload {
        directory: server.path().to_string_lossy().to_string(),
        item_type: "world".to_string(),
        source_path: archive.to_string_lossy().to_string(),
    })
    .unwrap();

    assert_eq!(entry_names(server.path()), vec!["mserve.json", "worlds"]);
    let worlds = server.path().join("worlds");
    assert_eq!(entry_names(&worlds), vec!["survival"]);
    assert_eq!(read(&worlds.join("survival").join("level.dat")), "nbt");
}

#[test]
fn world_zip_with_one_top_level_world_folder_is_flattened() {
    // BUG-017: a downloaded map is usually zipped as `MyMap/level.dat`.
    let server = upload_world_zip(
        "world.zip",
        &[
            ("world/level.dat", "nbt"),
            ("world/region/r.0.0.mca", "region"),
        ],
    );
    let world = server.path().join("world");
    assert_eq!(read(&world.join("level.dat")), "nbt");
    assert_eq!(read(&world.join("region").join("r.0.0.mca")), "region");
    assert!(!world.join("world").exists());
    // No staging folder is left behind.
    assert_eq!(entry_names(server.path()), vec!["world"]);
    assert_eq!(list_worlds(server.path()).len(), 1);
}

#[test]
fn flattened_world_takes_the_zip_name_and_ignores_macos_metadata_and_loose_files() {
    let server = upload_world_zip(
        "Skyblock Map.zip",
        &[
            ("Skyblock/level.dat", "nbt"),
            ("__MACOSX/Skyblock/._level.dat", "meta"),
            ("README.txt", "credits"),
        ],
    );
    let world = server.path().join("Skyblock Map");
    assert_eq!(read(&world.join("level.dat")), "nbt");
    assert_eq!(entry_names(&world), vec!["level.dat"]);
    assert_eq!(entry_names(server.path()), vec!["Skyblock Map"]);
}

#[test]
fn world_zip_with_level_dat_at_its_root_is_extracted_as_is() {
    let server = upload_world_zip(
        "survival.zip",
        &[("level.dat", "nbt"), ("region/r.0.0.mca", "region")],
    );
    let world = server.path().join("survival");
    assert_eq!(read(&world.join("level.dat")), "nbt");
    assert_eq!(entry_names(&world), vec!["level.dat", "region"]);
}

const SPLIT_WORLD: &[(&str, &str)] = &[
    ("world/level.dat", "overworld"),
    ("world/region/r.0.0.mca", "region"),
    ("world_nether/level.dat", "nether"),
    ("world_nether/DIM-1/region/r.0.0.mca", "nether region"),
    // A dimension folder without its own level.dat is still recognized.
    ("world_the_end/DIM1/region/r.0.0.mca", "end region"),
];

#[test]
fn split_world_zip_installs_each_dimension_folder_at_the_server_root() {
    let server = upload_world_zip("survival.zip", SPLIT_WORLD);
    assert_eq!(
        entry_names(server.path()),
        vec!["world", "world_nether", "world_the_end"]
    );
    let root = server.path();
    assert_eq!(read(&root.join("world").join("level.dat")), "overworld");
    assert_eq!(
        read(&root.join("world_nether").join("DIM-1/region/r.0.0.mca")),
        "nether region"
    );
    assert_eq!(
        read(&root.join("world_the_end").join("DIM1/region/r.0.0.mca")),
        "end region"
    );
    assert_eq!(list_worlds(root).len(), 3);
}

#[test]
fn split_world_zip_inside_one_wrapper_folder_is_installed_the_same_way() {
    let mut entries: Vec<(String, &str)> = SPLIT_WORLD
        .iter()
        .map(|(name, contents)| (format!("MyMap/{name}"), *contents))
        .collect();
    entries.push(("README.txt".to_string(), "credits"));
    entries.push(("__MACOSX/MyMap/._world".to_string(), "meta"));
    let entries: Vec<(&str, &str)> = entries
        .iter()
        .map(|(name, contents)| (name.as_str(), *contents))
        .collect();

    let server = upload_world_zip("MyMap.zip", &entries);
    assert_eq!(
        entry_names(server.path()),
        vec!["world", "world_nether", "world_the_end"]
    );
    assert_eq!(
        read(&server.path().join("world").join("level.dat")),
        "overworld"
    );
}

/// Uploads a world zip expected to be refused; returns the error and
/// checks the server directory was left empty.
fn refused_world_zip(entries: &[(&str, &str)]) -> String {
    let server = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("maps.zip");
    write_zip(&archive, entries);
    let err = upload_server_item_blocking(&UploadItemPayload {
        directory: server.path().to_string_lossy().to_string(),
        item_type: "world".to_string(),
        source_path: archive.to_string_lossy().to_string(),
    })
    .unwrap_err();
    assert!(entry_names(server.path()).is_empty());
    err
}

#[test]
fn world_zip_with_no_recognizable_world_is_refused() {
    let err = refused_world_zip(&[("notes/readme.txt", "hi")]);
    assert_eq!(err, UNRECOGNIZED_WORLD_ZIP);
    assert!(!err.contains('\u{2014}'));

    let err = refused_world_zip(&[("region/r.0.0.mca", "region")]);
    assert_eq!(err, UNRECOGNIZED_WORLD_ZIP);
}

#[test]
fn world_zip_leaves_out_folders_that_are_not_worlds() {
    let server = upload_world_zip(
        "Castle.zip",
        &[
            ("Castle/level.dat", "nbt"),
            ("Castle Resource Pack/pack.mcmeta", "{}"),
        ],
    );
    assert_eq!(entry_names(server.path()), vec!["Castle"]);
    assert_eq!(read(&server.path().join("Castle").join("level.dat")), "nbt");

    let server = upload_world_zip(
        "survival.zip",
        &[
            ("world/level.dat", "nbt"),
            ("world_nether/DIM-1/region/r.0.0.mca", "region"),
            ("screenshots/a.png", "png"),
        ],
    );
    assert_eq!(entry_names(server.path()), vec!["world", "world_nether"]);
}

fn preview(server: &Path, item_type: &str, source: &Path) -> Result<UploadPreview, String> {
    preview_server_item_upload_blocking(&UploadItemPayload {
        directory: server.to_string_lossy().to_string(),
        item_type: item_type.to_string(),
        source_path: source.to_string_lossy().to_string(),
    })
}

#[test]
fn preview_lists_the_worlds_a_split_zip_installs_and_the_ones_it_replaces() {
    let server = tempfile::tempdir().unwrap();
    fs::create_dir_all(server.path().join("world")).unwrap();
    fs::write(server.path().join("world").join("level.dat"), "live").unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("CoolMap.zip");
    write_zip(&archive, SPLIT_WORLD);

    assert_eq!(
        preview(server.path(), "world", &archive).unwrap(),
        UploadPreview {
            names: vec![
                "world".to_string(),
                "world_nether".to_string(),
                "world_the_end".to_string()
            ],
            replaces: vec!["world".to_string()],
        }
    );
    // Nothing was extracted or changed.
    assert_eq!(entry_names(server.path()), vec!["world"]);
    assert_eq!(read(&server.path().join("world").join("level.dat")), "live");
}

#[test]
fn preview_names_a_single_world_after_the_zip_or_folder() {
    let server = tempfile::tempdir().unwrap();
    fs::create_dir_all(server.path().join("Skyblock")).unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("Skyblock.zip");
    write_zip(&archive, &[("Skyblock Map/level.dat", "nbt")]);
    assert_eq!(
        preview(server.path(), "world", &archive).unwrap(),
        UploadPreview {
            names: vec!["Skyblock".to_string()],
            replaces: vec!["Skyblock".to_string()],
        }
    );

    let folder = source.path().join("Lobby");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("level.dat"), "nbt").unwrap();
    assert_eq!(
        preview(server.path(), "world", &folder).unwrap(),
        UploadPreview {
            names: vec!["Lobby".to_string()],
            replaces: vec![],
        }
    );
}

#[test]
fn preview_refuses_a_zip_with_no_world() {
    let server = tempfile::tempdir().unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("maps.zip");
    write_zip(&archive, &[("notes/readme.txt", "hi")]);
    assert_eq!(
        preview(server.path(), "world", &archive).unwrap_err(),
        UNRECOGNIZED_WORLD_ZIP
    );
}

#[test]
fn upload_clears_a_staging_folder_left_by_an_interrupted_upload() {
    let server = tempfile::tempdir().unwrap();
    let leftover = server.path().join(".old.mserve-upload");
    fs::create_dir_all(&leftover).unwrap();
    fs::write(leftover.join("level.dat"), "partial").unwrap();
    let source = tempfile::tempdir().unwrap();
    let archive = source.path().join("fresh.zip");
    write_zip(&archive, &[("level.dat", "nbt")]);
    upload_server_item_blocking(&UploadItemPayload {
        directory: server.path().to_string_lossy().to_string(),
        item_type: "world".to_string(),
        source_path: archive.to_string_lossy().to_string(),
    })
    .unwrap();
    assert_eq!(entry_names(server.path()), vec!["fresh"]);
}
