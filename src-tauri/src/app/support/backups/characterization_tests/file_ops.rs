//! Copying, moving and zipping folders.

use super::*;
use std::io::Write;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;

#[test]
fn copy_dir_filtered_skips_anything_whose_path_contains_session_lock() {
    let source = tempfile::tempdir().unwrap();
    write_file(&source.path().join("a").join("b.txt"), "b");
    write_file(&source.path().join("session.lock"), "lock");
    write_file(&source.path().join("old-session.lock.bak"), "bak");
    write_file(
        &source.path().join("session.lock.d").join("inner.txt"),
        "inner",
    );
    fs::create_dir_all(source.path().join("empty")).unwrap();

    let destination = tempfile::tempdir().unwrap();
    let target = destination.path().join("copy");
    copy_dir_filtered(source.path(), &target).unwrap();

    assert_eq!(read(&target.join("a").join("b.txt")), "b");
    assert!(target.join("empty").is_dir());
    assert!(!target.join("session.lock").exists());
    // Substring match: these are skipped too.
    assert!(!target.join("old-session.lock.bak").exists());
    assert!(!target.join("session.lock.d").exists());
}

#[test]
fn copy_dir_filtered_skips_what_a_cut_off_write_left() {
    // (BUG-126) Plugins have .tmp files of their own, which are copied.
    let dir = tempfile::tempdir().unwrap();
    let plugins = dir.path().join("plugins");
    write_file(&plugins.join("a.jar"), "a");
    write_file(&plugins.join("data.tmp"), "data");
    write_file(&plugins.join(".mserve-0a1b2c3d.tmp"), "half a jar");

    let copy = dir.path().join("copy");
    copy_dir_filtered(&plugins, &copy).unwrap();

    assert!(copy.join("a.jar").exists());
    assert!(copy.join("data.tmp").exists());
    assert!(!copy.join(".mserve-0a1b2c3d.tmp").exists());
}

#[test]
fn copy_dir_filtered_fails_for_a_missing_source() {
    let dir = tempfile::tempdir().unwrap();
    let err = copy_dir_filtered(&dir.path().join("missing"), &dir.path().join("out")).unwrap_err();
    assert!(err.starts_with("Failed to read "), "{err}");
    // The destination is created before the source is read.
    assert!(dir.path().join("out").is_dir());
}

#[test]
fn move_directory_with_fallback_moves_and_creates_parents() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    write_file(&src.join("f.txt"), "f");
    let dest = dir.path().join("nested").join("deeper").join("dest");

    move_directory_with_fallback(&src, &dest).unwrap();
    assert!(!src.exists());
    assert_eq!(read(&dest.join("f.txt")), "f");

    // Same path is a no-op.
    move_directory_with_fallback(&dest, &dest).unwrap();
    assert!(dest.join("f.txt").exists());
}

#[test]
fn swap_files_exchanges_contents() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("server.jar");
    let b = dir.path().join("inactive").join("other.jar");
    write_file(&a, "A");
    write_file(&b, "B");

    swap_files(&a, &b).unwrap();
    assert_eq!(read(&a), "B");
    assert_eq!(read(&b), "A");
    // No temp file is left behind.
    let leftovers: Vec<_> = fs::read_dir(dir.path().join("inactive"))
        .unwrap()
        .flatten()
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mserve.swap.")
        })
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn swap_files_validates_both_sides() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.jar");
    let b = dir.path().join("b.jar");
    assert!(swap_files(&a, &a).is_ok());
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Current server jar file does not exist in server directory."
    );
    write_file(&a, "A");
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Selected jar file does not exist."
    );
    fs::create_dir_all(&b).unwrap();
    assert_eq!(
        swap_files(&a, &b).unwrap_err(),
        "Selected jar file does not exist."
    );
}

fn write_zip(path: &Path, entries: &[(&str, Option<&str>)]) {
    let file = fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(file);
    let options = SimpleFileOptions::default();
    for (name, contents) in entries {
        match contents {
            Some(contents) => {
                writer.start_file(*name, options).unwrap();
                writer.write_all(contents.as_bytes()).unwrap();
            }
            None => writer.add_directory(*name, options).unwrap(),
        }
    }
    writer.finish().unwrap();
}

#[test]
fn extract_zip_writes_files_and_directories() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("a.zip");
    write_zip(
        &archive,
        &[
            ("empty/", None),
            ("level.dat", Some("root")),
            ("region/r.0.0.mca", Some("region")),
        ],
    );
    let out = dir.path().join("out");
    extract_zip_to_directory(&archive, &out).unwrap();
    assert!(out.join("empty").is_dir());
    assert_eq!(read(&out.join("level.dat")), "root");
    assert_eq!(read(&out.join("region").join("r.0.0.mca")), "region");
}

#[test]
fn extract_zip_keeps_a_top_level_folder() {
    // The extractor stays literal; world upload unwraps a single `MyWorld/`
    // folder itself (BUG-017, see `world_zip_plan` in commands/items/world_zip.rs).
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("MyWorld.zip");
    write_zip(&archive, &[("MyWorld/level.dat", Some("nbt"))]);
    let out = dir.path().join("MyWorld");
    extract_zip_to_directory(&archive, &out).unwrap();
    assert!(!out.join("level.dat").exists());
    assert_eq!(read(&out.join("MyWorld").join("level.dat")), "nbt");
}

#[test]
fn extract_zip_rejects_path_traversal_and_non_zips() {
    let dir = tempfile::tempdir().unwrap();
    let archive = dir.path().join("evil.zip");
    write_zip(
        &archive,
        &[("ok.txt", Some("ok")), ("../evil.txt", Some("evil"))],
    );
    let out = dir.path().join("out");
    assert_eq!(
        extract_zip_to_directory(&archive, &out).unwrap_err(),
        "Invalid zip entry path."
    );
    assert!(!dir.path().join("evil.txt").exists());
    // Entries before the bad one were already written.
    assert_eq!(read(&out.join("ok.txt")), "ok");

    let not_zip = dir.path().join("plain.zip");
    fs::write(&not_zip, "not a zip").unwrap();
    assert!(extract_zip_to_directory(&not_zip, &dir.path().join("out2")).is_err());
    assert!(extract_zip_to_directory(&dir.path().join("missing.zip"), &out).is_err());
}

#[test]
fn add_path_to_zip_round_trips_through_extract() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("world");
    write_file(&root.join("level.dat"), "nbt");
    write_file(&root.join("region").join("r.0.0.mca"), "region");

    let archive_path = dir.path().join("world.zip");
    {
        let file = fs::File::create(&archive_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = SimpleFileOptions::default();
        for entry in WalkDir::new(&root) {
            add_path_to_zip(&mut writer, &root, entry.unwrap().path(), options).unwrap();
        }
        writer.finish().unwrap();
    }

    let mut archive = zip::ZipArchive::new(fs::File::open(&archive_path).unwrap()).unwrap();
    let mut names: Vec<String> = (0..archive.len())
        .map(|index| archive.by_index(index).unwrap().name().to_string())
        .collect();
    names.sort();
    // The root itself is skipped; separators are always forward slashes.
    assert_eq!(names, vec!["level.dat", "region/", "region/r.0.0.mca"]);
    let mut contents = String::new();
    archive
        .by_name("region/r.0.0.mca")
        .unwrap()
        .read_to_string(&mut contents)
        .unwrap();
    assert_eq!(contents, "region");

    let out = dir.path().join("out");
    extract_zip_to_directory(&archive_path, &out).unwrap();
    assert_eq!(read(&out.join("level.dat")), "nbt");
}

#[test]
fn add_path_to_zip_rejects_paths_outside_root() {
    let dir = tempfile::tempdir().unwrap();
    let mut writer = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    let err = add_path_to_zip(
        &mut writer,
        &dir.path().join("root"),
        &dir.path().join("elsewhere"),
        SimpleFileOptions::default(),
    );
    assert!(err.is_err());
}
