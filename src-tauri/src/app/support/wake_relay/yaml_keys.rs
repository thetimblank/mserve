//! Reads and sets one scalar in a block-style YAML file (Paper's configs) by its
//! key path, editing only that line. Every other line keeps its exact text, so
//! comments, order and the server's own formatting survive. Flow style
//! (`proxies: {…}`) is refused rather than guessed at.

/// One `key: value` (or `key:` mapping parent) line.
struct Entry {
    path: Vec<String>,
    line: usize,
    indent: usize,
    /// Byte range of the value in the line; empty for a mapping parent.
    value: std::ops::Range<usize>,
    is_parent: bool,
}

/// The key of a `key: …` line (quotes stripped) and the byte offset just past
/// its colon, or `None` for a line that isn't a mapping entry.
fn split_key(text: &str) -> Option<(String, usize)> {
    let bytes = text.as_bytes();
    let (key, after_key) = match bytes.first()? {
        quote @ (b'"' | b'\'') => {
            let close = text[1..].find(char::from(*quote))? + 1;
            (text[1..close].to_string(), close + 1)
        }
        _ => {
            let mut end = None;
            for (index, byte) in bytes.iter().enumerate() {
                if *byte == b':' && bytes.get(index + 1).is_none_or(|next| *next == b' ') {
                    end = Some(index);
                    break;
                }
            }
            let end = end?;
            (text[..end].trim_end().to_string(), end)
        }
    };
    if bytes.get(after_key) != Some(&b':') || key.is_empty() {
        return None;
    }
    Some((key, after_key + 1))
}

/// Where the value after a colon starts and ends, without a trailing comment.
fn value_range(text: &str, from: usize) -> std::ops::Range<usize> {
    let rest = &text[from..];
    let start = from + (rest.len() - rest.trim_start().len());
    if text[start..].starts_with('#') {
        return start..start;
    }
    let mut end = text.len();
    let mut quote = None;
    let bytes = text.as_bytes();
    for index in start..text.len() {
        match (quote, bytes[index]) {
            (None, b'"' | b'\'') if index == start => quote = Some(bytes[index]),
            (Some(open), byte) if byte == open => quote = None,
            (None, b'#') if index > start && bytes[index - 1] == b' ' => {
                end = index;
                break;
            }
            _ => {}
        }
    }
    start..start + text[start..end].trim_end().len()
}

fn entries(lines: &[&str]) -> Vec<Entry> {
    let mut found = Vec::new();
    let mut stack: Vec<(usize, String)> = Vec::new();
    let mut block_scalar: Option<usize> = None;
    for (index, raw) in lines.iter().enumerate() {
        let line = raw.trim_end_matches('\r');
        let trimmed = line.trim_start_matches(' ');
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        if let Some(scalar_indent) = block_scalar {
            if indent > scalar_indent {
                continue;
            }
            block_scalar = None;
        }
        if trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("---") {
            continue;
        }
        let Some((key, after_colon)) = split_key(trimmed) else {
            continue;
        };
        while stack.last().is_some_and(|(open, _)| *open >= indent) {
            stack.pop();
        }
        let value = value_range(line, indent + after_colon);
        let mut path: Vec<String> = stack.iter().map(|(_, key)| key.clone()).collect();
        path.push(key.clone());
        let is_parent = value.is_empty();
        if is_parent {
            stack.push((indent, key));
        } else if matches!(line.as_bytes()[value.start], b'|' | b'>') {
            block_scalar = Some(indent);
        }
        found.push(Entry {
            path,
            line: index,
            indent,
            value,
            is_parent,
        });
    }
    found
}

fn matches(entry: &Entry, path: &[&str]) -> bool {
    entry.path.len() == path.len() && entry.path.iter().zip(path).all(|(a, b)| a == b)
}

/// The scalar at `path` (quotes stripped), or `None` when the key is missing.
pub(super) fn get_scalar(text: &str, path: &[&str]) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let entry = entries(&lines)
        .into_iter()
        .find(|entry| matches(entry, path) && !entry.is_parent)?;
    let value = &lines[entry.line].trim_end_matches('\r')[entry.value];
    Some(
        value
            .strip_prefix(['"', '\''])
            .and_then(|inner| inner.strip_suffix(['"', '\'']))
            .unwrap_or(value)
            .to_string(),
    )
}

/// `text` with the scalar at `path` set to `value` (written as is), adding the
/// key, and any missing parents, when the file doesn't have it yet.
pub(super) fn set_scalar(text: &str, path: &[&str], value: &str) -> Result<String, String> {
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let borrowed: Vec<&str> = lines.iter().map(String::as_str).collect();
    let found = entries(&borrowed);

    if let Some(entry) = found.iter().find(|entry| matches(entry, path)) {
        let line = &lines[entry.line];
        let ending = if line.ends_with('\r') { "\r" } else { "" };
        let body = line.trim_end_matches('\r');
        let updated = if entry.is_parent {
            // `key:` with nothing after it: a null scalar, or a mapping whose
            // children we would orphan.
            let has_children = found
                .iter()
                .any(|other| other.path.len() > path.len() && other.path.starts_with(&entry.path));
            if has_children {
                return Err(format!("{} is not a single value.", path.join(".")));
            }
            format!("{}: {value}{ending}", body.trim_end())
        } else {
            format!(
                "{}{value}{}{ending}",
                &body[..entry.value.start],
                &body[entry.value.end..]
            )
        };
        lines[entry.line] = updated;
        return Ok(lines.join("\n"));
    }

    // The deepest parent mapping that already exists.
    let mut parent: Option<&Entry> = None;
    for depth in (1..path.len()).rev() {
        if let Some(entry) = found.iter().find(|entry| matches(entry, &path[..depth])) {
            if !entry.is_parent {
                return Err(format!(
                    "{} is written in a form mserve can't edit.",
                    path[..depth].join(".")
                ));
            }
            parent = Some(entry);
            break;
        }
    }

    let (insert_at, base_indent, existing) = match parent {
        Some(entry) => {
            let child_indent = found
                .iter()
                .find(|other| other.line > entry.line && other.indent > entry.indent)
                .filter(|other| other.path.len() == entry.path.len() + 1)
                .map_or(entry.indent + 2, |other| other.indent);
            (entry.line + 1, child_indent, entry.path.len())
        }
        None => {
            // Append at the end, after the last non-empty line.
            while lines.last().is_some_and(|line| line.trim().is_empty()) {
                lines.pop();
            }
            (lines.len(), 0, 0)
        }
    };
    let ending = if newline == "\r\n" { "\r" } else { "" };
    let mut added = Vec::new();
    for (offset, key) in path[existing..].iter().enumerate() {
        let indent = " ".repeat(base_indent + offset * 2);
        if existing + offset + 1 == path.len() {
            added.push(format!("{indent}{key}: {value}{ending}"));
        } else {
            added.push(format!("{indent}{key}:{ending}"));
        }
    }
    let appended_at_end = parent.is_none();
    lines.splice(insert_at..insert_at, added);
    let mut out = lines.join("\n");
    if appended_at_end {
        out.push_str(newline);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAPER_GLOBAL: &str = "_version: 29\nproxies:\n  bungee-cord:\n    online-mode: true\n  proxy-protocol: false\n  velocity:\n    enabled: false\n    online-mode: true\n    secret: ''\nscoreboards:\n  save-empty-scoreboard-teams: true\n";

    #[test]
    fn reads_nested_scalars_by_path() {
        assert_eq!(
            get_scalar(PAPER_GLOBAL, &["proxies", "proxy-protocol"]).as_deref(),
            Some("false")
        );
        assert_eq!(
            get_scalar(PAPER_GLOBAL, &["proxies", "velocity", "enabled"]).as_deref(),
            Some("false")
        );
        assert_eq!(
            get_scalar(PAPER_GLOBAL, &["proxies", "velocity", "secret"]).as_deref(),
            Some("")
        );
        // The same key name in another section is not it.
        assert_eq!(get_scalar(PAPER_GLOBAL, &["proxies", "online-mode"]), None);
        assert_eq!(get_scalar(PAPER_GLOBAL, &["proxies"]), None);
    }

    #[test]
    fn setting_a_scalar_changes_only_its_line() {
        let updated = set_scalar(PAPER_GLOBAL, &["proxies", "proxy-protocol"], "true").unwrap();
        assert_eq!(
            updated,
            PAPER_GLOBAL.replace("proxy-protocol: false", "proxy-protocol: true")
        );
        // A trailing comment and CRLF endings are kept.
        let commented = "proxies:\r\n  proxy-protocol: false # off\r\n";
        assert_eq!(
            set_scalar(commented, &["proxies", "proxy-protocol"], "true").unwrap(),
            "proxies:\r\n  proxy-protocol: true # off\r\n"
        );
    }

    #[test]
    fn a_missing_key_is_added_under_its_parent_or_at_the_end() {
        let without = "_version: 29\nproxies:\n    velocity:\n        enabled: false\nmisc: {}\n";
        let updated = set_scalar(without, &["proxies", "proxy-protocol"], "true").unwrap();
        // The parent's own child indent is followed.
        assert_eq!(
            updated,
            "_version: 29\nproxies:\n    proxy-protocol: true\n    velocity:\n        enabled: false\nmisc: {}\n"
        );
        assert_eq!(
            get_scalar(&updated, &["proxies", "proxy-protocol"]).as_deref(),
            Some("true")
        );

        let fresh = set_scalar("", &["proxies", "proxy-protocol"], "true").unwrap();
        assert_eq!(fresh, "proxies:\n  proxy-protocol: true\n");
        let legacy = set_scalar(
            "verbose: false\n\n",
            &["settings", "proxy-protocol"],
            "true",
        )
        .unwrap();
        assert_eq!(
            legacy,
            "verbose: false\nsettings:\n  proxy-protocol: true\n"
        );
    }

    #[test]
    fn flow_style_and_block_scalars_are_handled_safely() {
        assert!(set_scalar("proxies: {}\n", &["proxies", "proxy-protocol"], "true").is_err());
        // A block scalar's content is not read as keys.
        let text = "motd: |\n  proxy-protocol: true\nproxies:\n  proxy-protocol: false\n";
        assert_eq!(get_scalar(text, &["proxy-protocol"]), None);
        assert_eq!(
            get_scalar(text, &["proxies", "proxy-protocol"]).as_deref(),
            Some("false")
        );
        // Quoted values and keys.
        let quoted = "proxies:\n  'proxy-protocol': \"true\"\n";
        assert_eq!(
            get_scalar(quoted, &["proxies", "proxy-protocol"]).as_deref(),
            Some("true")
        );
    }
}
