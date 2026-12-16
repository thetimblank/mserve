//! The JVM options a start really uses: the command line plus what Java reads
//! on its own, from `@argfiles` and the environment.

use std::fs;
use std::path::Path;

/// Every JVM option in effect for `java <launch_args>` started in `directory`.
/// `env` looks up a variable of the environment the process will get.
pub(in crate::app) fn effective_jvm_options(
    directory: &Path,
    launch_args: &[String],
    env: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let from_env = |name| split_options(&env(name).unwrap_or_default(), false);

    // The java launcher (JDK 9+) puts JDK_JAVA_OPTIONS before its arguments and
    // expands argfiles in both.
    let mut options = Vec::new();
    for arg in from_env("JDK_JAVA_OPTIONS").iter().chain(launch_args) {
        match arg.strip_prefix('@') {
            Some(file) => options.extend(read_argfile(&directory.join(file))),
            None => options.push(arg.clone()),
        }
    }
    // The JVM itself reads these two, where `@` means nothing.
    options.extend(from_env("JAVA_TOOL_OPTIONS"));
    options.extend(from_env("_JAVA_OPTIONS"));
    options
}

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
}
