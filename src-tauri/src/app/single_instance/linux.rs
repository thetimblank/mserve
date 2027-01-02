//! An abstract socket: a name the kernel keeps, with no file behind it and no
//! session bus needed.

use std::io::ErrorKind;
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixDatagram};

/// The bound socket. `None` if it couldn't be made: mserve then starts unguarded.
pub(super) struct Lock(Option<UnixDatagram>);

impl Lock {
    pub(super) fn wait_for_launch(&self) {
        loop {
            match &self.0 {
                Some(socket) if socket.recv(&mut [0]).is_ok() => return,
                Some(_) => {}
                None => std::thread::park(),
            }
        }
    }
}

/// These names are shared by every user of the machine, so it has the user's id.
fn address(identifier: &str) -> std::io::Result<SocketAddr> {
    let user = unsafe { libc::getuid() };
    SocketAddr::from_abstract_name(format!("{identifier}.{user}"))
}

pub(super) fn claim(identifier: &str) -> Option<Lock> {
    match address(identifier).and_then(|address| UnixDatagram::bind_addr(&address)) {
        Ok(socket) => Some(Lock(Some(socket))),
        Err(err) if err.kind() == ErrorKind::AddrInUse => None,
        Err(err) => {
            eprintln!("[Launch] Could not check whether MSERVE is already running: {err}");
            Some(Lock(None))
        }
    }
}

pub(super) fn signal_running(identifier: &str) {
    let sent = address(identifier).and_then(|address| {
        let socket = UnixDatagram::unbound()?;
        // Never wait for an mserve that doesn't read.
        socket.set_nonblocking(true)?;
        socket.send_to_addr(&[1], &address)
    });
    if let Err(err) = sent {
        eprintln!("[Launch] Could not reach the running MSERVE: {err}");
    }
}
