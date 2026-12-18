//! Runs a command with a time limit.

use super::kill_process_tree;
use super::lifetime::{
    isolate_in_own_process_group, release_child_from_app_lifetime, tie_child_to_app_lifetime,
};
use std::io::Read;
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{io, thread};

/// How an [`output_with_timeout`] run ended.
pub(in crate::app) enum BoundedOutput {
    Finished(Output),
    TimedOut,
}

/// Like `Command::output`, but gives up once `timeout` passes: the child and
/// its whole process tree are killed and [`BoundedOutput::TimedOut`] comes
/// back. stdout/stderr are drained on their own threads so a chatty child
/// can't stall on a full pipe while we wait, and the child is tied to mserve's
/// lifetime so quitting mserve mid-run doesn't orphan it.
pub(in crate::app) fn output_with_timeout(
    command: &mut Command,
    timeout: Duration,
) -> io::Result<BoundedOutput> {
    const POLL_INTERVAL: Duration = Duration::from_millis(100);
    /// How long to wait for the pipes to close after the child exits. Only a
    /// leftover grandchild holding a pipe open needs this; its output is lost.
    const PIPE_GRACE: Duration = Duration::from_secs(5);

    isolate_in_own_process_group(command);
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();
    tie_child_to_app_lifetime(&child);
    let stdout = drain_pipe(child.stdout.take());
    let stderr = drain_pipe(child.stderr.take());

    let deadline = Instant::now() + timeout;
    let status = loop {
        let wait_error = match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => None,
            Err(err) => Some(err),
        };
        let now = Instant::now();
        if wait_error.is_some() || now >= deadline {
            // The tree kill covers anything the child spawned (taskkill /T on
            // Windows, the process group on Unix); `Child::kill` is the
            // fallback for the direct child. The reader threads are dropped,
            // not joined, so a stray grandchild holding a pipe can't block us.
            let _ = kill_process_tree(pid);
            let _ = child.kill();
            let _ = child.wait();
            release_child_from_app_lifetime(pid);
            return match wait_error {
                Some(err) => Err(err),
                None => Ok(BoundedOutput::TimedOut),
            };
        }
        thread::sleep(POLL_INTERVAL.min(deadline - now));
    };
    release_child_from_app_lifetime(pid);

    let collect =
        |reader: mpsc::Receiver<Vec<u8>>| reader.recv_timeout(PIPE_GRACE).unwrap_or_default();
    Ok(BoundedOutput::Finished(Output {
        status,
        stdout: collect(stdout),
        stderr: collect(stderr),
    }))
}

/// Reads `pipe` to the end on its own thread and sends the bytes back once it
/// closes. A missing pipe yields a receiver that is already disconnected.
fn drain_pipe(pipe: Option<impl Read + Send + 'static>) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    if let Some(mut pipe) = pipe {
        thread::spawn(move || {
            let mut buffer = Vec::new();
            let _ = pipe.read_to_end(&mut buffer);
            let _ = sender.send(buffer);
        });
    }
    receiver
}
