//! The one RCON connection of a running server, shared by every caller:
//! telemetry, the players panel, console commands, the whitelist reload and
//! stop. A connection per request made the server log a connect and a
//! disconnect each time.

use super::RconClient;
use crate::app::RconConfig;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::Duration;

/// Connect, read and write timeout of a session's connection.
const SESSION_TIMEOUT: Duration = Duration::from_millis(1500);

const CLOSED_ERROR: &str = "The server's RCON connection was closed.";

/// A run's RCON link: where to connect, the credentials, and the connection
/// itself, opened on first use and kept for the whole run. Clones share the
/// connection.
///
/// **Locking:** `ServerRuntime::rcon` is cloned out under the brief `processes`
/// lock, and the I/O happens on this session's own lock afterwards. Never wait
/// for a session while holding `processes` (`close` only try-locks, so it is
/// safe there). An exchange may take `processes` briefly, as stop does to mark
/// the runtime stopping.
#[derive(Clone)]
pub(in crate::app) struct RconSession {
    host: String,
    config: RconConfig,
    shared: Arc<Shared>,
}

#[derive(Default)]
struct Shared {
    client: Mutex<Option<RconClient>>,
    /// Set by `close`: the session never connects again.
    closed: AtomicBool,
}

/// Why one attempt failed.
enum Failure {
    /// No connection: the server is unreachable, rejected the password, or the
    /// session was closed.
    Connect(String),
    /// Connected, then the exchange failed. `lost` means the connection broke
    /// (and was dropped), so a fresh one might succeed. `unsent` means it was
    /// a held connection the server had already closed: nothing in the
    /// exchange got any reply, so nothing in it ran.
    Exchange {
        error: String,
        lost: bool,
        unsent: bool,
    },
}

impl Failure {
    fn into_message(self) -> String {
        match self {
            Failure::Connect(error) | Failure::Exchange { error, .. } => error,
        }
    }
}

impl RconSession {
    pub(in crate::app) fn new(host: impl Into<String>, config: RconConfig) -> Self {
        RconSession {
            host: host.into(),
            config,
            shared: Arc::default(),
        }
    }

    /// Runs one console command and returns its reply. See `run` for when it
    /// is sent again.
    pub(in crate::app) fn command(&self, command: &str) -> Result<String, String> {
        self.run(|client| client.command(command))
    }

    /// Runs `exchange` on the open connection, connecting first when there is
    /// none or the server has closed it. The lock is held for the whole
    /// exchange, so callers never interleave packets.
    ///
    /// Only when the held connection turns out dead before the server answered
    /// anything (it closed it between two uses) does the exchange run again, on
    /// a fresh connection. Any other failure is final: the command may have run.
    /// Use `query` for read-only exchanges, which are always safe to repeat.
    pub(in crate::app) fn run<T>(
        &self,
        mut exchange: impl FnMut(&mut RconClient) -> Result<T, String>,
    ) -> Result<T, String> {
        let mut slot = self.lock();
        match self.attempt(&mut slot, &mut exchange) {
            Err(Failure::Exchange { unsent: true, .. }) => self
                .attempt(&mut slot, exchange)
                .map_err(Failure::into_message),
            result => result.map_err(Failure::into_message),
        }
    }

    /// Like `run`, for exchanges that are safe to repeat (reads such as `tps`,
    /// `list` or a game rule query): when the connection breaks mid-exchange,
    /// it reconnects once and runs the exchange again.
    pub(in crate::app) fn query<T>(
        &self,
        exchange: impl FnMut(&mut RconClient) -> Result<T, String>,
    ) -> Result<T, String> {
        self.query_locked(self.lock(), exchange)
    }

    fn query_locked<T>(
        &self,
        mut slot: MutexGuard<'_, Option<RconClient>>,
        mut exchange: impl FnMut(&mut RconClient) -> Result<T, String>,
    ) -> Result<T, String> {
        match self.attempt(&mut slot, &mut exchange) {
            Err(Failure::Exchange { lost: true, .. }) => self
                .attempt(&mut slot, exchange)
                .map_err(Failure::into_message),
            result => result.map_err(Failure::into_message),
        }
    }

    /// `query` for the supervisor's telemetry: `None` instead of waiting while
    /// another caller holds the session, so a slow exchange elsewhere never
    /// delays lifecycle detection.
    pub(in crate::app) fn try_query<T>(
        &self,
        exchange: impl FnMut(&mut RconClient) -> Result<T, String>,
    ) -> Option<Result<T, String>> {
        let slot = match self.shared.client.try_lock() {
            Ok(slot) => slot,
            Err(TryLockError::WouldBlock) => return None,
            Err(TryLockError::Poisoned(poisoned)) => {
                let mut slot = poisoned.into_inner();
                *slot = None;
                slot
            }
        };
        Some(self.query_locked(slot, exchange))
    }

    /// Ends the session: the connection is dropped and never reopened, so a
    /// clone still held by a caller can't reach the server's next run. An
    /// exchange in progress finishes, then drops it. Doesn't block. Dropping
    /// the last clone closes the connection too.
    pub(in crate::app) fn close(&self) {
        self.shared.closed.store(true, Ordering::SeqCst);
        match self.shared.client.try_lock() {
            Ok(mut slot) => *slot = None,
            Err(TryLockError::Poisoned(poisoned)) => *poisoned.into_inner() = None,
            Err(TryLockError::WouldBlock) => {}
        }
    }

    fn is_closed(&self) -> bool {
        self.shared.closed.load(Ordering::SeqCst)
    }

    /// The connection slot. A panic mid-exchange poisons the lock and may have
    /// left the stream mid-packet, so the connection is dropped then.
    fn lock(&self) -> MutexGuard<'_, Option<RconClient>> {
        self.shared.client.lock().unwrap_or_else(|poisoned| {
            let mut slot = poisoned.into_inner();
            *slot = None;
            slot
        })
    }

    fn attempt<T>(
        &self,
        slot: &mut Option<RconClient>,
        exchange: impl FnOnce(&mut RconClient) -> Result<T, String>,
    ) -> Result<T, Failure> {
        if self.is_closed() {
            *slot = None;
            return Err(Failure::Connect(CLOSED_ERROR.to_string()));
        }
        if slot.as_ref().is_some_and(|client| !client.is_usable()) {
            *slot = None;
        }
        let reused = slot.is_some();
        let client = match slot {
            Some(client) => client,
            None => slot.insert(
                RconClient::connect(
                    &self.host,
                    self.config.port,
                    &self.config.password,
                    SESSION_TIMEOUT,
                )
                .map_err(Failure::Connect)?,
            ),
        };
        let replies = client.replies;
        let result = exchange(client);
        let lost = client.broken;
        let unsent = reused && lost && client.unanswered && client.replies == replies;
        if lost || self.is_closed() {
            *slot = None;
        }
        result.map_err(|error| Failure::Exchange {
            error,
            lost,
            unsent,
        })
    }

    /// Whether a connection is open right now.
    #[cfg(test)]
    pub(in crate::app) fn is_connected(&self) -> bool {
        self.shared
            .client
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{read_request, write_response};
    use super::*;
    use crate::app::TpsCommandState;
    use crate::app::support::testkit::{ClosedPort, FakeMinecraftServer, FakeServerConfig};
    use crate::app::support::{collect_tps_via_rcon, query_online_players};
    use std::net::{TcpListener, TcpStream};
    use std::sync::atomic::AtomicUsize;

    fn session_for(server: &FakeMinecraftServer) -> RconSession {
        RconSession::new(
            server.host.clone(),
            RconConfig {
                port: server.rcon_port.unwrap(),
                password: "secret".to_string(),
            },
        )
    }

    /// An RCON server that accepts one connection per handler, answers the
    /// auth, then hands the stream to the handler. Dropping the stream closes
    /// that connection. Returns the session and the accepted-connection count,
    /// which also counts connections beyond the handlers.
    fn scripted(handlers: Vec<fn(&mut TcpStream)>) -> (RconSession, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let accepted = Arc::new(AtomicUsize::new(0));
        let counter = accepted.clone();
        std::thread::spawn(move || {
            for handler in handlers {
                let (mut stream, _) = listener.accept().unwrap();
                counter.fetch_add(1, Ordering::SeqCst);
                let auth_id = read_request(&mut stream);
                write_response(&mut stream, auth_id, "");
                handler(&mut stream);
            }
            // Keep counting for a moment, so an unexpected reconnect shows up.
            listener.set_nonblocking(true).unwrap();
            let until = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < until {
                if listener.accept().is_ok() {
                    counter.fetch_add(1, Ordering::SeqCst);
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        });
        let config = RconConfig {
            port,
            password: "pw".to_string(),
        };
        (RconSession::new("127.0.0.1", config), accepted)
    }

    fn reply(stream: &mut TcpStream, body: &str) {
        let id = read_request(stream);
        write_response(stream, id, body);
    }

    #[test]
    fn commands_and_clones_share_one_connection() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let session = session_for(&server);
        for _ in 0..3 {
            assert!(session.command("tps").unwrap().starts_with("TPS"));
        }
        let clone = session.clone();
        clone.command("list").unwrap();
        assert!(session.is_connected());
        assert_eq!(server.rcon_connection_count(), 1);
    }

    #[test]
    fn telemetry_polls_and_player_queries_use_one_connection() {
        // Regression (U1): the players panel connected for every poll and
        // Paper logged a "Thread RCON Client" started/shutting down pair each
        // time, while telemetry kept a connection of its own.
        let server = FakeMinecraftServer::start(FakeServerConfig {
            commands: vec![(
                "list uuids".to_string(),
                "There are 1 of a max of 20 players online: Steve (uuid-1)".to_string(),
            )],
            ..FakeServerConfig::default()
        });
        let directory = tempfile::tempdir().unwrap();
        let session = session_for(&server);
        let mut state = TpsCommandState::Unknown;

        for _ in 0..5 {
            assert_eq!(collect_tps_via_rcon(&session, &mut state), Some(20.0));
        }
        for _ in 0..3 {
            let players = query_online_players(&session.clone(), directory.path()).unwrap();
            assert_eq!(players.online, 1);
        }
        assert_eq!(server.rcon_connection_count(), 1);
    }

    #[test]
    fn reconnects_when_the_server_closed_the_idle_connection() {
        let (session, accepted) = scripted(vec![
            |stream: &mut TcpStream| reply(stream, "first"),
            |stream: &mut TcpStream| reply(stream, "second"),
        ]);
        assert_eq!(session.command("list").unwrap(), "first");
        // Let the close reach the client before the next command looks for it.
        std::thread::sleep(Duration::from_millis(150));
        // Not a retry: the closed connection is noticed before sending.
        assert_eq!(session.command("list").unwrap(), "second");
        assert_eq!(accepted.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failed_command_is_dropped_with_its_connection_and_never_resent() {
        // Reads the command, then closes without a reply. The command may have
        // run (think `stop` or `say`), so it must not go out a second time.
        let (session, accepted) = scripted(vec![|stream: &mut TcpStream| {
            read_request(stream);
        }]);
        assert!(session.command("say hi").is_err());
        assert!(!session.is_connected());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_command_on_a_connection_the_server_dropped_unanswered_goes_out_again() {
        // The server closed the held connection as the command arrived, without
        // a byte of reply: nothing ran, so it goes out on a fresh connection.
        let (session, accepted) = scripted(vec![
            |stream: &mut TcpStream| {
                reply(stream, "first");
                read_request(stream);
            },
            |stream: &mut TcpStream| reply(stream, "second"),
        ]);
        assert_eq!(session.command("list").unwrap(), "first");
        assert_eq!(session.command("say hi").unwrap(), "second");
        assert_eq!(accepted.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_exchange_that_was_partly_answered_is_not_sent_again() {
        let (session, accepted) = scripted(vec![|stream: &mut TcpStream| {
            reply(stream, "connected");
            reply(stream, "ran");
            read_request(stream);
        }]);
        session.command("list").unwrap();
        let result = session.run(|client| {
            client.command("op Steve")?;
            client.command("say hi")
        });
        assert!(result.is_err());
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(accepted.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_idle_connection_with_unread_bytes_is_replaced() {
        // A late fragment sits in the socket (and a close may follow it), so
        // the next command gets a fresh connection instead of a doubtful one.
        let (session, accepted) = scripted(vec![
            |stream: &mut TcpStream| {
                let id = read_request(stream);
                write_response(stream, id, "first");
                write_response(stream, id, "late fragment");
                std::thread::sleep(Duration::from_millis(300));
            },
            |stream: &mut TcpStream| reply(stream, "second"),
        ]);
        assert_eq!(session.command("list").unwrap(), "first");
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(session.command("list").unwrap(), "second");
        assert_eq!(accepted.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn telemetry_skips_instead_of_waiting_for_a_busy_session() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let session = session_for(&server);
        session
            .run(|client| {
                assert!(session.try_query(|client| client.command("tps")).is_none());
                client.command("list")
            })
            .unwrap();
        let tps = session.try_query(|client| client.command("tps"));
        assert!(tps.unwrap().unwrap().starts_with("TPS"));
    }

    #[test]
    fn a_query_reconnects_once_when_the_connection_breaks() {
        let (session, accepted) = scripted(vec![
            |stream: &mut TcpStream| {
                read_request(stream);
            },
            |stream: &mut TcpStream| reply(stream, "There are 0 of a max of 20 players online: "),
        ]);
        let reply = session.query(|client| client.command("list")).unwrap();
        assert!(reply.starts_with("There are 0"));
        assert_eq!(accepted.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_query_reports_an_unreachable_server_without_retrying() {
        let closed = ClosedPort::reserve();
        let session = RconSession::new(
            "127.0.0.1",
            RconConfig {
                port: closed.port,
                password: "pw".to_string(),
            },
        );
        assert!(session.query(|client| client.command("tps")).is_err());
        assert!(!session.is_connected());
    }

    #[test]
    fn a_closed_session_drops_its_connection_and_never_reconnects() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let session = session_for(&server);
        session.command("tps").unwrap();
        let held_by_a_caller = session.clone();

        session.close();

        assert!(!session.is_connected());
        assert_eq!(held_by_a_caller.command("tps").unwrap_err(), CLOSED_ERROR);
        assert_eq!(server.rcon_connection_count(), 1);
    }

    #[test]
    fn closing_during_an_exchange_drops_the_connection_after_it() {
        let server = FakeMinecraftServer::start(FakeServerConfig::default());
        let session = session_for(&server);
        let reply = session.run(|client| {
            // The run end closes the session while this exchange holds it.
            session.close();
            client.command("tps")
        });
        assert!(reply.unwrap().starts_with("TPS"));
        assert!(!session.is_connected());
    }
}
