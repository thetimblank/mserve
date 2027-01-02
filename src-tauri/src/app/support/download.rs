//! Shared HTTP plumbing for every download and remote lookup: one client
//! builder, a per-user scratch directory, and a streaming download that verifies
//! its checksum and never leaves a partial file behind.

use super::core::replace_file_with;
use md5::Md5;
use sha1::Sha1;
use sha2::{Digest, Sha256, Sha512};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Identifies mserve to the APIs it calls (Modrinth asks for a contact pointer).
const USER_AGENT: &str = concat!(
    "mserve/",
    env!("CARGO_PKG_VERSION"),
    " (github.com/thetimblank/mserve)"
);

/// Blocking HTTP client with the mserve User-Agent and a whole-request timeout.
pub(in crate::app) fn http_client(timeout: Duration) -> Result<reqwest::blocking::Client, String> {
    reqwest::blocking::Client::builder()
        .timeout(timeout)
        .user_agent(USER_AGENT)
        .build()
        .map_err(|err| err.to_string())
}

/// Per-user scratch root for downloads and caches (`<root>/<name>`, created on
/// demand). Linux's `/tmp` is shared by every account, so a predictable
/// `/tmp/mserve` could be pre-created or symlinked by another user; there the
/// user's cache dir is used instead. Windows and macOS temp dirs are per-user.
pub(in crate::app) fn scratch_dir(name: &str) -> Result<PathBuf, String> {
    #[cfg(target_os = "linux")]
    let root = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(|| super::home_dir().join(".cache"))
        .join("mserve");
    #[cfg(not(target_os = "linux"))]
    let root = std::env::temp_dir().join("mserve");

    let dir = root.join(name);
    fs::create_dir_all(&dir).map_err(|err| err.to_string())?;
    Ok(dir)
}

/// A hash the downloaded bytes must match (hex, case-insensitive).
pub(in crate::app) enum Checksum {
    /// Only an integrity check (catches corrupt or truncated downloads), not a
    /// security guarantee. Use it only when a provider publishes nothing stronger.
    Md5(String),
    Sha1(String),
    Sha256(String),
    Sha512(String),
}

impl Checksum {
    /// Builds a checksum from an optional hex string, ignoring blanks.
    pub(in crate::app) fn from_hex(make: fn(String) -> Self, value: Option<&str>) -> Option<Self> {
        value
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| make(value.to_string()))
    }
}

enum Hasher {
    Md5(Md5),
    Sha1(Sha1),
    Sha256(Sha256),
    Sha512(Sha512),
}

impl Hasher {
    fn for_checksum(checksum: &Checksum) -> (Self, &str) {
        match checksum {
            Checksum::Md5(hex) => (Self::Md5(Md5::new()), hex),
            Checksum::Sha1(hex) => (Self::Sha1(Sha1::new()), hex),
            Checksum::Sha256(hex) => (Self::Sha256(Sha256::new()), hex),
            Checksum::Sha512(hex) => (Self::Sha512(Sha512::new()), hex),
        }
    }

    fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Md5(hasher) => hasher.update(bytes),
            Self::Sha1(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
            Self::Sha512(hasher) => hasher.update(bytes),
        }
    }

    fn finalize_hex(self) -> String {
        match self {
            Self::Md5(hasher) => format!("{:x}", hasher.finalize()),
            Self::Sha1(hasher) => format!("{:x}", hasher.finalize()),
            Self::Sha256(hasher) => format!("{:x}", hasher.finalize()),
            Self::Sha512(hasher) => format!("{:x}", hasher.finalize()),
        }
    }
}

/// Hashes the file at `path` and compares it with `checksum`.
pub(in crate::app) fn file_matches_checksum(
    path: &Path,
    checksum: &Checksum,
) -> Result<bool, String> {
    let (mut hasher, expected) = Hasher::for_checksum(checksum);
    let mut file = fs::File::open(path).map_err(|err| err.to_string())?;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|err| err.to_string())?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize_hex().eq_ignore_ascii_case(expected))
}

/// Streams `url` into `destination` (creating its parent), reporting
/// `(downloaded, total)` after each chunk. Fails on a non-success status, an
/// empty body, or a checksum mismatch. `destination` only changes once the whole
/// download passed those checks, so a failed or interrupted one leaves the file
/// that was there, or none. Returns the number of bytes written.
pub(in crate::app) fn download_to_file(
    client: &reqwest::blocking::Client,
    url: &str,
    destination: &Path,
    checksum: Option<&Checksum>,
    mut on_chunk: impl FnMut(u64, Option<u64>),
) -> Result<u64, String> {
    let mut response = client.get(url).send().map_err(|err| err.to_string())?;
    if !response.status().is_success() {
        return Err(format!(
            "Download of {url} failed with HTTP status {}.",
            response.status().as_u16()
        ));
    }

    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|err| err.to_string())?;
    }

    let total = response.content_length();
    replace_file_with(destination, None, |file| {
        let mut hasher = checksum.map(Hasher::for_checksum);
        let mut downloaded: u64 = 0;
        let mut buffer = [0u8; 64 * 1024];
        loop {
            let read = response.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            if let Some((hasher, _)) = hasher.as_mut() {
                hasher.update(&buffer[..read]);
            }
            file.write_all(&buffer[..read])?;
            downloaded = downloaded.saturating_add(read as u64);
            on_chunk(downloaded, total);
        }

        if downloaded == 0 {
            return Err(io::Error::other(format!(
                "The download from {url} was empty."
            )));
        }

        if let Some((hasher, expected)) = hasher
            && !hasher.finalize_hex().eq_ignore_ascii_case(expected)
        {
            return Err(io::Error::other(format!(
                "The download from {url} failed integrity verification."
            )));
        }

        Ok(downloaded)
    })
    .map_err(|err| err.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_from_hex_ignores_blank_values() {
        assert!(Checksum::from_hex(Checksum::Sha256, None).is_none());
        assert!(Checksum::from_hex(Checksum::Sha256, Some("  ")).is_none());
        assert!(matches!(
            Checksum::from_hex(Checksum::Sha256, Some(" ab ")),
            Some(Checksum::Sha256(hex)) if hex == "ab"
        ));
    }

    #[test]
    fn hashers_produce_lowercase_hex() {
        let (mut hasher, _) = Hasher::for_checksum(&Checksum::Sha1(String::new()));
        hasher.update(b"abc");
        assert_eq!(
            hasher.finalize_hex(),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );

        let (mut hasher, _) = Hasher::for_checksum(&Checksum::Sha256(String::new()));
        hasher.update(b"abc");
        assert_eq!(
            hasher.finalize_hex(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );

        let (mut hasher, _) = Hasher::for_checksum(&Checksum::Md5(String::new()));
        hasher.update(b"abc");
        assert_eq!(hasher.finalize_hex(), "900150983cd24fb0d6963f7d28e17f72");
    }

    /// Answers every request on a loopback port with `response` and returns the URL.
    fn serve(response: &'static str) -> String {
        use std::io::{BufRead, BufReader};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/server.jar", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                let mut reader = BufReader::new(&stream);
                while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                    line.clear();
                }
                let _ = (&stream).write_all(response.as_bytes());
            }
        });
        url
    }

    fn loopback_client() -> reqwest::blocking::Client {
        reqwest::blocking::Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()
            .unwrap()
    }

    const WHOLE: &str = "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nabc";

    #[test]
    fn a_failed_download_leaves_the_old_file_or_none() {
        // (BUG-126)
        let wrong_hash = Checksum::Sha1("00".to_string());
        let cases = [
            (
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                None,
            ),
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                None,
            ),
            // The connection drops halfway.
            (
                "HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nabc",
                None,
            ),
            (WHOLE, Some(&wrong_hash)),
        ];
        let client = loopback_client();
        for (response, checksum) in cases {
            let url = serve(response);
            let dir = tempfile::tempdir().unwrap();
            let jar = dir.path().join("server.jar");
            let entries = || fs::read_dir(dir.path()).unwrap().count();

            download_to_file(&client, &url, &jar, checksum, |_, _| {}).unwrap_err();
            assert_eq!(entries(), 0, "{response}");

            fs::write(&jar, "old jar").unwrap();
            download_to_file(&client, &url, &jar, checksum, |_, _| {}).unwrap_err();
            assert_eq!(fs::read(&jar).unwrap(), b"old jar", "{response}");
            assert_eq!(entries(), 1, "{response}");
        }
    }

    #[test]
    fn a_download_replaces_the_file_only_once_it_is_whole() {
        // (BUG-126) Also when the same file is downloaded twice at once.
        let dir = tempfile::tempdir().unwrap();
        let jar = dir.path().join("server.jar");
        fs::write(&jar, "old jar").unwrap();
        let client = loopback_client();
        let url = serve(WHOLE);
        let checksum = Checksum::Sha1("a9993e364706816aba3e25717850c26c9cd0d89d".to_string());

        let size = download_to_file(&client, &url, &jar, Some(&checksum), |_, _| {
            assert_eq!(fs::read(&jar).unwrap(), b"old jar");
            download_to_file(&client, &url, &jar, Some(&checksum), |_, _| {}).unwrap();
            assert_eq!(fs::read(&jar).unwrap(), b"abc");
            fs::write(&jar, "old jar").unwrap();
        });

        assert_eq!(size, Ok(3));
        assert_eq!(fs::read(&jar).unwrap(), b"abc");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn scratch_dir_is_created_under_an_mserve_root() {
        let dir = scratch_dir("unit-test-scratch").unwrap();
        assert!(dir.is_dir());
        assert!(
            dir.parent()
                .is_some_and(|parent| parent.ends_with("mserve"))
        );
        let _ = fs::remove_dir(dir);
    }
}
