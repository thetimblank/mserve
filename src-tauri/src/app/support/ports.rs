//! The address a server listens on, and whether the OS lets a server take a port.

use super::proxy_config::ProxyKind;
use super::sleep_listener::resolve_bind_host;
use socket2::{Domain, Socket, Type};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::path::Path;

/// What a server without a `server-ip` listens on.
pub(in crate::app) const ALL_INTERFACES: IpAddr = IpAddr::V4(Ipv4Addr::UNSPECIFIED);

/// The address the server in `directory` accepts players on: its `server-ip` (for
/// a proxy, the address in its own config file), or every interface. Not the
/// telemetry host, which is only where mserve connects to (loopback for a server
/// that listens everywhere).
///
/// For a proxy whose config file gives no answer, a telemetry host other than
/// loopback is the one hint that it is pinned.
pub(in crate::app) fn resolve_listen_ip(
    directory: &Path,
    provider_name: &str,
    telemetry_host: &str,
) -> IpAddr {
    let ip = match ProxyKind::from_provider_name(provider_name) {
        Some(proxy) => proxy
            .read_bind(directory)
            .and_then(|bind| resolve_ip(&bind.host))
            .or_else(|| resolve_ip(telemetry_host).filter(|ip| !ip.is_loopback())),
        None => resolve_ip(&resolve_bind_host(directory)),
    };
    ip.unwrap_or(ALL_INTERFACES)
}

/// `host` as an address, looked up when it is a name (IPv4 first, like the JVM).
fn resolve_ip(host: &str) -> Option<IpAddr> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (host, 0)
        .to_socket_addrs()
        .ok()?
        .map(|address| address.ip().to_canonical())
        .min_by_key(IpAddr::is_ipv6)
}

/// Whether servers listening on `a` and `b` can't share a port.
pub(in crate::app) fn listen_ips_overlap(a: IpAddr, b: IpAddr) -> bool {
    a.is_unspecified() || b.is_unspecified() || a == b
}

/// Whether the OS would let a server listening on `ip` take `port` right now.
/// Only a refused port counts as taken: other errors (no IPv6 on this PC, an
/// address it doesn't have) would fail the same way on every port.
pub(in crate::app) fn can_bind_port(ip: IpAddr, port: u16) -> bool {
    let is_free = |ip: IpAddr| {
        !matches!(
            bind_like_the_jvm(SocketAddr::new(ip, port)).map_err(|err| err.kind()),
            // Windows reports its reserved port ranges as "permission denied".
            Err(io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied)
        )
    };
    // The JVM listens on both IP families when the server isn't pinned.
    is_free(ip) && (!ip.is_unspecified() || is_free(Ipv6Addr::UNSPECIFIED.into()))
}

/// Binds and releases `address` with the JVM's socket options. On Linux, address
/// reuse ignores connections left in TIME_WAIT but still fails on a listener. On
/// Windows that option would share a port in use, and even a default socket may
/// overlap a listener on another address, so exclusive use is required.
fn bind_like_the_jvm(address: SocketAddr) -> io::Result<()> {
    let socket = Socket::new(Domain::for_address(address), Type::STREAM, None)?;
    if address.is_ipv6() {
        socket.set_only_v6(true)?;
    }
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    #[cfg(windows)]
    set_exclusive_address_use(&socket)?;
    socket.bind(&address.into())
}

#[cfg(windows)]
fn set_exclusive_address_use(socket: &Socket) -> io::Result<()> {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Networking::WinSock::{
        SO_EXCLUSIVEADDRUSE, SOCKET, SOL_SOCKET, setsockopt,
    };

    let enabled: i32 = 1;
    let result = unsafe {
        setsockopt(
            socket.as_raw_socket() as SOCKET,
            SOL_SOCKET,
            SO_EXCLUSIVEADDRUSE,
            std::ptr::from_ref(&enabled).cast(),
            std::mem::size_of_val(&enabled) as i32,
        )
    };
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    fn directory_with(properties: &str) -> tempfile::TempDir {
        let directory = tempfile::tempdir().unwrap();
        std::fs::write(directory.path().join("server.properties"), properties).unwrap();
        directory
    }

    fn ip(value: &str) -> IpAddr {
        value.parse().unwrap()
    }

    #[test]
    fn a_server_listens_on_server_ip_not_on_its_telemetry_host() {
        // BUG-040: an unpinned server was recorded as listening on the loopback
        // address telemetry connects to.
        for unpinned in ["", "server-ip=\n", "server-ip=0.0.0.0\n", "server-ip=::\n"] {
            let directory = directory_with(unpinned);
            for telemetry_host in ["127.0.0.1", "10.0.0.5"] {
                let listen_ip = resolve_listen_ip(directory.path(), "paper", telemetry_host);
                assert!(listen_ip.is_unspecified(), "{unpinned:?}: {listen_ip}");
            }
        }

        let pinned = directory_with("server-ip=192.168.1.10\n");
        let listen_ip = resolve_listen_ip(pinned.path(), "paper", "10.0.0.5");
        assert_eq!(listen_ip, ip("192.168.1.10"));

        let named = directory_with("server-ip=localhost\n");
        assert!(resolve_listen_ip(named.path(), "paper", "127.0.0.1").is_loopback());
    }

    #[test]
    fn a_proxy_listens_everywhere_unless_its_telemetry_host_says_otherwise() {
        // Proxies never read server.properties.
        let directory = directory_with("server-ip=192.168.1.10\n");
        assert!(resolve_listen_ip(directory.path(), "velocity", "127.0.0.1").is_unspecified());
        let listen_ip = resolve_listen_ip(directory.path(), "velocity", "10.0.0.5");
        assert_eq!(listen_ip, ip("10.0.0.5"));
    }

    #[test]
    fn a_proxy_listens_on_the_address_in_its_own_config_file() {
        // BUG-059
        let directory = tempfile::tempdir().unwrap();
        let velocity = directory.path().join("velocity.toml");
        std::fs::write(&velocity, "bind = \"192.168.1.10:25565\"\n").unwrap();
        for telemetry_host in ["127.0.0.1", "10.0.0.5"] {
            let listen_ip = resolve_listen_ip(directory.path(), "velocity", telemetry_host);
            assert_eq!(listen_ip, ip("192.168.1.10"));
        }

        // The file also wins when it says "every interface".
        std::fs::write(&velocity, "bind = \"[::]:25565\"\n").unwrap();
        assert!(resolve_listen_ip(directory.path(), "velocity", "10.0.0.5").is_unspecified());

        let config = "listeners:\n- host: 127.0.0.1:25577\n";
        std::fs::write(directory.path().join("config.yml"), config).unwrap();
        let listen_ip = resolve_listen_ip(directory.path(), "bungeecord", "127.0.0.1");
        assert_eq!(listen_ip, ip("127.0.0.1"));
    }

    #[test]
    fn a_port_held_by_another_process_cannot_be_bound() {
        // BUG-041. An unpinned server needs the port on every address, so a
        // holder on loopback alone blocks it (Windows allows that overlap
        // unless the socket asks for exclusive use, which the JVM does).
        let loopback = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = loopback.local_addr().unwrap().port();
        assert!(!can_bind_port(ALL_INTERFACES, port));
        assert!(!can_bind_port(ip("127.0.0.1"), port));

        let wildcard = TcpListener::bind("0.0.0.0:0").unwrap();
        let port = wildcard.local_addr().unwrap().port();
        assert!(!can_bind_port(ALL_INTERFACES, port));

        // Dev servers often listen on ::1 only. Skipped without IPv6.
        if let Ok(ipv6) = TcpListener::bind((Ipv6Addr::LOCALHOST, 0)) {
            let port = ipv6.local_addr().unwrap().port();
            assert!(!can_bind_port(ALL_INTERFACES, port));
        }
    }

    #[test]
    fn a_released_port_can_be_bound() {
        // Retried: a parallel test may grab the port in between.
        for ip in [ALL_INTERFACES, ip("127.0.0.1")] {
            let bindable = (0..5).any(|_| {
                let listener = TcpListener::bind((ip, 0)).unwrap();
                let port = listener.local_addr().unwrap().port();
                drop(listener);
                can_bind_port(ip, port)
            });
            assert!(bindable, "{ip}");
        }
    }
}
