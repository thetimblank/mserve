//! The JVM options a start really uses: the command line plus what Java reads
//! on its own, from `@argfiles` and the environment.

use super::file_read_error;
use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

/// Where a JVM option in effect came from.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::app) enum OptionSource {
    CommandLine,
    /// The `@file` or `-XX:VMOptionsFile=` argument that names it.
    ArgFile(String),
    /// An environment variable Java reads.
    Variable(&'static str),
}

/// Every JVM option in effect for `java <launch_args>` started in `directory`,
/// in the order Java applies them (of two heap sizes, the later one wins).
/// `env` looks up a variable of the environment the process will get.
pub(in crate::app) fn effective_jvm_options(
    directory: &Path,
    launch_args: &[String],
    env: impl Fn(&str) -> Option<String>,
) -> Vec<(OptionSource, String)> {
    let from_env = |name: &'static str| {
        split_options(&env(name).unwrap_or_default(), false)
            .into_iter()
            .map(move |option| (OptionSource::Variable(name), option))
    };

    // The JVM itself reads this one and `_JAVA_OPTIONS`, where `@` means nothing:
    // this one before the command line, that one after it.
    let mut options: Vec<_> = from_env("JAVA_TOOL_OPTIONS").collect();
    // The java launcher (JDK 9+) puts JDK_JAVA_OPTIONS before its arguments and
    // expands argfiles in both.
    let command_line = launch_args
        .iter()
        .map(|arg| (OptionSource::CommandLine, arg.clone()));
    for (source, arg) in from_env("JDK_JAVA_OPTIONS").chain(command_line) {
        match arg.strip_prefix('@') {
            Some(file) => {
                let source = match source {
                    OptionSource::CommandLine => OptionSource::ArgFile(arg.clone()),
                    variable => variable,
                };
                let expanded = read_argfile(&directory.join(file));
                options.extend(expanded.into_iter().map(|option| (source.clone(), option)));
            }
            None => options.push((source, arg)),
        }
    }
    options.extend(from_env("_JAVA_OPTIONS"));
    expand_vm_options_files(directory, options)
}

/// `options` with each `-XX:VMOptionsFile=` replaced by what the file holds, as
/// the JVM does wherever the option is given (Java 9+). Such a file is split like
/// the environment variables: quotes, but no comments or escapes.
fn expand_vm_options_files(
    directory: &Path,
    options: Vec<(OptionSource, String)>,
) -> Vec<(OptionSource, String)> {
    let mut expanded = Vec::with_capacity(options.len());
    for (source, option) in options {
        let Some(file) = option.strip_prefix("-XX:VMOptionsFile=") else {
            expanded.push((source, option));
            continue;
        };
        // Unreadable: java refuses to start and says why.
        let text = fs::read(directory.join(file)).unwrap_or_default();
        let source = match source {
            OptionSource::CommandLine => OptionSource::ArgFile(option),
            outer => outer,
        };
        expanded.extend(
            split_options(&String::from_utf8_lossy(&text), false)
                .into_iter()
                .map(|option| (source.clone(), option)),
        );
    }
    expanded
}

/// The garbage collector flags still on after `options`, such as `UseZGC`.
/// HotSpot refuses to start when two collectors are on.
pub(in crate::app) fn selected_collectors<'a>(
    options: impl IntoIterator<Item = &'a str>,
) -> BTreeSet<&'static str> {
    const COLLECTORS: &[&str] = &[
        "UseG1GC",
        "UseSerialGC",
        "UseParallelGC",
        "UseParallelOldGC",
        "UseConcMarkSweepGC",
        "UseZGC",
        "UseShenandoahGC",
        "UseEpsilonGC",
    ];
    let mut selected = BTreeSet::new();
    for option in options {
        let Some(switch) = option.strip_prefix("-XX:") else {
            continue;
        };
        let (on, name) = match (switch.strip_prefix('+'), switch.strip_prefix('-')) {
            (Some(name), _) => (true, name),
            (_, Some(name)) => (false, name),
            _ => continue,
        };
        if let Some(name) = COLLECTORS.iter().copied().find(|known| *known == name) {
            if on {
                selected.insert(name);
            } else {
                selected.remove(name);
            }
        }
    }
    selected
}

/// The collector a flag belongs to: `UseParallelOldGC` is part of the parallel one.
pub(in crate::app) fn collector_family(flag: &str) -> &str {
    if flag == "UseParallelOldGC" {
        "UseParallelGC"
    } else {
        flag
    }
}

/// The options of an argfile mserve is about to add to a launch on its own.
/// `Err` says why it must be left out: Java could not start with it.
pub(in crate::app) fn read_user_argfile(path: &Path) -> Result<Vec<String>, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let bytes = fs::read(path).map_err(|err| file_read_error(&name, &err))?;
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) || bytes.contains(&0) {
        return Err(format!(
            "{name} isn't saved in a way Java can read. Save it as UTF-8."
        ));
    }
    // Java reads a byte order mark as part of the first word. It only gets away
    // with that when a `#` follows, which drops the word as a comment.
    let text = match bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]) {
        Some(rest) if rest.starts_with(b"#") => rest,
        Some(_) => {
            return Err(format!(
                "{name} starts with a byte order mark, which Java can't read. Save it as UTF-8 without BOM."
            ));
        }
        None => &bytes,
    };
    let options = split_options(&String::from_utf8_lossy(text), true);

    // Java takes a word that isn't an option as the class to run.
    let mut words = options.iter();
    while let Some(word) = words.next() {
        if OPTIONS_WITH_SEPARATE_VALUE.contains(&word.as_str()) {
            words.next();
        } else if !word.starts_with('-') {
            return Err(format!(
                "{name} has \"{word}\", which is not a Java option."
            ));
        }
    }

    let families: BTreeSet<_> = selected_collectors(options.iter().map(String::as_str))
        .into_iter()
        .map(collector_family)
        .collect();
    if families.len() > 1 {
        return Err(format!("{name} picks more than one garbage collector."));
    }
    Ok(options)
}

/// JVM options that take their value as the next token (`--add-opens x=y`).
pub(in crate::app) const OPTIONS_WITH_SEPARATE_VALUE: &[&str] = &[
    "--add-opens",
    "--add-exports",
    "--add-reads",
    "--add-modules",
    "--enable-native-access",
    "--module-path",
    "--upgrade-module-path",
    "--patch-module",
    "--limit-modules",
    "-cp",
    "-classpath",
    "--class-path",
    // Java's module path. Not among the extra launch flags: Paper uses `-p`.
    "-p",
];

/// Empty when the file can't be read: java refuses to start and says why.
fn read_argfile(path: &Path) -> Vec<String> {
    fs::read(path)
        .map(|bytes| split_options(&String::from_utf8_lossy(&bytes), true))
        .unwrap_or_default()
}

/// Splits on whitespace outside quotes, as java does. Only argfiles have `#`
/// comments and, inside quotes, backslash escapes; there an open quote ends with
/// the line unless a backslash continues it.
fn split_options(text: &str, argfile: bool) -> Vec<String> {
    let mut options = vec![String::new()];
    let mut quote = None;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        let option = options.last_mut().expect("starts with one option");
        match quote {
            Some(open) if ch == open => quote = None,
            Some(_) if argfile && ch == '\\' => match chars.next() {
                Some('\r' | '\n') => while chars.next_if(char::is_ascii_whitespace).is_some() {},
                escaped => option.extend(escaped),
            },
            Some(_) if argfile && matches!(ch, '\r' | '\n') => {
                quote = None;
                options.push(String::new());
            }
            Some(_) => option.push(ch),
            None if matches!(ch, '"' | '\'') => quote = Some(ch),
            None if argfile && ch == '#' => {
                while chars.next_if(|ch| !matches!(ch, '\r' | '\n')).is_some() {}
            }
            None if ch.is_ascii_whitespace() => options.push(String::new()),
            None => option.push(ch),
        }
    }
    options.retain(|option| !option.is_empty());
    options
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn argfile_options_follow_javas_quotes_escapes_and_comments() {
        let text = concat!(
            "# -XX:+UseSerialGC\r\n",
            "-Xss2M\t-Dpath=C:\\mc  # trailing -XX:+UseParallelGC\r\n",
            "\"-Dnote=it's \\\"x # y\\\"\" -Dname='a b'c\n",
            "\"-Dlong=one \\\r\n   two\" -Da=1\n",
            "-Downer=Tim's server\n",
            "-XX:+UseZGC",
        );
        assert_eq!(
            split_options(text, true),
            [
                "-Xss2M",
                "-Dpath=C:\\mc",
                "-Dnote=it's \"x # y\"",
                "-Dname=a bc",
                "-Dlong=one two",
                "-Da=1",
                "-Downer=Tims server",
                "-XX:+UseZGC",
            ]
        );
    }

    #[test]
    fn environment_options_have_quotes_but_no_escapes_or_comments() {
        assert_eq!(
            split_options("  -Da=\"C:\\my dir\\\" #x -XX:+UseZGC ", false),
            ["-Da=C:\\my dir\\", "#x", "-XX:+UseZGC"]
        );
    }

    fn user_argfile(bytes: &[u8]) -> Result<Vec<String>, String> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("user_jvm_args.txt");
        fs::write(&path, bytes).unwrap();
        read_user_argfile(&path)
    }

    #[test]
    fn user_argfiles_java_can_start_with_are_read() {
        // (BUG-095) The installer's file is only comments.
        assert_eq!(user_argfile(b"# Xmx sets the RAM.\n# -Xmx4G\n"), Ok(vec![]));
        assert_eq!(user_argfile(b""), Ok(vec![]));
        assert_eq!(
            user_argfile(b"\xEF\xBB\xBF# comment\r\n-Xss2M\r\n"),
            Ok(vec!["-Xss2M".to_string()])
        );
        for text in [
            "--add-opens java.base/java.lang=ALL-UNNAMED",
            "-XX:+UseParallelGC -XX:+UseParallelOldGC",
            "-XX:+UseZGC -XX:-UseZGC -XX:+UseG1GC",
        ] {
            assert!(user_argfile(text.as_bytes()).is_ok(), "{text}");
        }
    }

    #[test]
    fn user_argfiles_java_could_not_start_with_are_refused() {
        // (BUG-095) Each of these stops `java` before the server runs.
        let cases: [(&[u8], &str); 7] = [
            (b"\xEF\xBB\xBF-Xss2M", "byte order mark"),
            (b"\xEF\xBB\xBF\n# comment", "byte order mark"),
            (b"\xFF\xFE-\0X\0", "Save it as UTF-8"),
            (b"Xmx8G", "\"Xmx8G\""),
            (b"@other.txt", "\"@other.txt\""),
            (b"-Xmx 8G", "\"8G\""),
            (
                b"-XX:+UseZGC -XX:+UseG1GC",
                "more than one garbage collector",
            ),
        ];
        for (bytes, reason) in cases {
            let error = user_argfile(bytes).unwrap_err();
            assert!(error.starts_with("user_jvm_args.txt"), "{error}");
            assert!(error.contains(reason), "{error}");
        }
    }
}
