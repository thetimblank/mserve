//! Where a proxy listens, read from its own config file. Proxies never read
//! server.properties.

use std::fs;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum ProxyKind {
    Velocity,
    /// BungeeCord and its fork Waterfall.
    BungeeCord,
}

/// The address and port a proxy's config file tells it to listen on.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::app) struct ProxyBind {
    /// An address or a name, without the brackets of an IPv6 address.
    pub(in crate::app) host: String,
    pub(in crate::app) port: u16,
}

impl ProxyKind {
    /// `None` when the provider isn't a proxy.
    pub(in crate::app) fn from_provider_name(name: &str) -> Option<Self> {
        let name = name.to_lowercase();
        if name.contains("velocity") {
            Some(Self::Velocity)
        } else if name.contains("bungee") || name.contains("waterfall") {
            Some(Self::BungeeCord)
        } else {
            None
        }
    }

    /// The port this proxy listens on when its config file doesn't say.
    pub(in crate::app) fn default_port(self) -> u16 {
        match self {
            Self::Velocity => 25565,
            Self::BungeeCord => 25577,
        }
    }

    /// `None` when the file is missing, unreadable or has no usable address.
    pub(in crate::app) fn read_bind(self, directory: &Path) -> Option<ProxyBind> {
        let read = |file: &str| {
            let bytes = fs::read(directory.join(file)).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        };
        match self {
            Self::Velocity => {
                let config: toml::Table = read("velocity.toml")?.parse().ok()?;
                parse_bind(config.get("bind")?.as_str()?)
            }
            Self::BungeeCord => parse_bind(first_listener_host(&read("config.yml")?)?),
        }
    }
}

/// `host:port`, where both proxies take a missing port as 25565.
fn parse_bind(value: &str) -> Option<ProxyBind> {
    let value = value.trim();
    let (host, port) = if let Some(ipv6) = value.strip_prefix('[') {
        let (host, rest) = ipv6.split_once(']')?;
        let port = if rest.is_empty() {
            None
        } else {
            Some(rest.strip_prefix(':')?)
        };
        (host, port)
    } else {
        match value.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (value, None),
        }
    };
    let port = port.map_or(Some(25565), |port| port.parse().ok())?;
    (!host.is_empty() && port > 0).then(|| ProxyBind {
        host: host.to_string(),
        port,
    })
}

/// The `host` of the first entry under `listeners:` in BungeeCord's config.yml.
/// Covers the block style BungeeCord itself writes, which saves a YAML parser
/// for this one value.
fn first_listener_host(text: &str) -> Option<&str> {
    let mut lines = text
        .lines()
        .filter(|line| {
            let line = line.trim_start();
            !line.is_empty() && !line.starts_with('#')
        })
        .skip_while(|line| !line.starts_with("listeners:"))
        .skip(1);

    // `- key: value` opens the listener, and its other keys line up with `key`.
    // Anything deeper is nested or a wrapped value, anything shallower ends it.
    let first = lines.next()?;
    let first_key = first.trim_start().strip_prefix('-')?.trim_start();
    let column = first.len() - first_key.len();
    let indent = |line: &str| line.len() - line.trim_start().len();
    std::iter::once(first_key)
        .chain(
            lines
                .take_while(|line| indent(line) >= column)
                .filter(|line| indent(line) == column)
                .map(str::trim_start),
        )
        .find_map(|line| line.strip_prefix("host:"))
        .map(yaml_scalar)
}

/// A one-line YAML value without its quotes or trailing comment.
pub(super) fn yaml_scalar(raw: &str) -> &str {
    let raw = raw.trim();
    for quote in ['"', '\''] {
        if let Some(quoted) = raw.strip_prefix(quote) {
            return quoted.split(quote).next().unwrap_or(quoted);
        }
    }
    raw.split(" #").next().unwrap_or(raw).trim_end()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bind(kind: ProxyKind, text: &str) -> Option<(String, u16)> {
        let directory = tempfile::tempdir().unwrap();
        let file = match kind {
            ProxyKind::Velocity => "velocity.toml",
            ProxyKind::BungeeCord => "config.yml",
        };
        fs::write(directory.path().join(file), text).unwrap();
        kind.read_bind(directory.path())
            .map(|bind| (bind.host, bind.port))
    }

    fn at(host: &str, port: u16) -> Option<(String, u16)> {
        Some((host.to_string(), port))
    }

    #[test]
    fn velocity_bind_is_read() {
        // BUG-059
        for (text, expected) in [
            (
                "# Config version\nconfig-version = \"2.7\"\nbind = \"0.0.0.0:25577\"\n",
                at("0.0.0.0", 25577),
            ),
            (
                "bind = '10.0.0.5:25570' # LAN only\r\n",
                at("10.0.0.5", 25570),
            ),
            ("bind = \"[::]:25577\"\n", at("::", 25577)),
            ("bind = \"localhost:25577\"\n", at("localhost", 25577)),
            // Both proxies take a missing port as 25565.
            ("bind = \"10.0.0.5\"\n", at("10.0.0.5", 25565)),
            // Only the top-level key counts.
            ("[servers]\nbind = \"127.0.0.1:30066\"\n", None),
            ("#bind = \"0.0.0.0:25577\"\n", None),
            ("bind = \"0.0.0.0:99999\"\n", None),
            ("bind = \"\"\n", None),
            ("bind = \n", None),
        ] {
            assert_eq!(bind(ProxyKind::Velocity, text), expected, "{text:?}");
        }
    }

    #[test]
    fn bungeecord_listener_host_is_read() {
        // BUG-059. The default config.yml, cut down.
        let default = "server_connect_timeout: 5000
listeners:
- query_port: 25577
  motd: '&1Another Bungee server that has a long name, so the writer
    host: wraps it'
  # host: 1.2.3.4:5
  forced_hosts:
    pvp.md-5.net: pvp
    host: lobby
  proxy_protocol: false
  host: 0.0.0.0:25577
  max_players: 1
servers:
  lobby:
    address: localhost:25565
";
        for (text, expected) in [
            (default, at("0.0.0.0", 25577)),
            (
                "listeners:\r\n  - host: \"[::]:25578\" # both families\r\n    max_players: 1\r\n",
                at("::", 25578),
            ),
            (
                "listeners:\n- host: 10.0.0.5:25570 # LAN\n",
                at("10.0.0.5", 25570),
            ),
            (
                "listeners:\n- host: '10.0.0.5:25570'\n- host: 10.0.0.6:25571\n",
                at("10.0.0.5", 25570),
            ),
            // The first listener counts, also when only the second has a host.
            (
                "listeners:\n- max_players: 1\n- host: 10.0.0.6:25571\n",
                None,
            ),
            ("servers:\n- host: 10.0.0.6:25571\n", None),
            ("listeners:\n- host: unix:/run/proxy.sock\n", None),
            ("listeners: []\n", None),
            ("", None),
        ] {
            assert_eq!(bind(ProxyKind::BungeeCord, text), expected, "{text:?}");
        }
    }

    #[test]
    fn a_missing_config_file_has_no_bind() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(ProxyKind::Velocity.read_bind(directory.path()), None);
        assert_eq!(ProxyKind::BungeeCord.read_bind(directory.path()), None);
    }
}
