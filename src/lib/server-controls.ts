/**
 * Imperative start/stop/restart/force-kill helpers shared by the server card,
 * the dashboard, the network canvas context menu, and network-wide
 * orchestration. Each helper drives an optimistic status, toasts on failure, and
 * resolves to `true` on success (never throws) so callers can sequence them
 * without try/catch. Commands that only *begin* a transition (start, stop,
 * restart, sleep) leave the final status to the authoritative
 * `server-runtime-state` event; use {@link waitForServerReady} /
 * {@link waitForServerStopped} to sequence on the real outcome.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';

import type { Server, ServerStatus } from '@/data/servers';
import { cancelBootRecovery } from '@/lib/server-start-recovery';
import { mapRuntimeStateToStatus, offlineServerStats, startingServerStats } from '@/lib/server-telemetry';
import type { ServerRuntimeSnapshot } from '@/pages/server/server-types';
import { getErrorMessage } from './utils';

export type ServerControlContext = {
	server: Pick<Server, 'id' | 'directory' | 'provider' | 'status'>;
	/** The already-resolved java executable path (from useServerJavaResolver). */
	javaExecutable?: string;
	setServerStatus: (id: string, status: ServerStatus) => void;
	updateServerStats: (id: string, stats: Partial<Server['stats']>) => void;
};

const delay = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

/** The backend's live lifecycle state for a server (not the store's, which may lag). */
export const getServerRuntimeState = (directory: string) =>
	invoke<ServerRuntimeSnapshot>('get_server_runtime', { directory }).then((runtime) => runtime.state);

/** What to show after a refused command: what the backend says, or `fallback` if it can't say. */
export const getStatusAfterFailure = <T>(directory: string, fallback: T) =>
	getServerRuntimeState(directory).then(mapRuntimeStateToStatus, () => fallback);

/** Counts a server's runtime events from now until `stop`. */
const watchRuntimeState = async (directory: string) => {
	let count = 0;
	const stop = await listen<{ directory: string }>('server-runtime-state', (event) => {
		if (event.payload.directory === directory) count += 1;
	}).catch(() => () => {});
	return { count: () => count, stop };
};

type RuntimeWatch = Awaited<ReturnType<typeof watchRuntimeState>>;

/** After a failed command, show whatever the backend says the server is doing. */
const refreshStatus = async (
	{ server, setServerStatus, updateServerStats }: ServerControlContext,
	events: RuntimeWatch,
) => {
	const seen = events.count();
	// With an event since the command, the status from before it is out of date.
	const status = await getStatusAfterFailure(server.directory, seen ? null : server.status);
	// An event that arrived meanwhile is newer than this answer, and already shown.
	if (status === null || events.count() !== seen) return;
	setServerStatus(server.id, status);
	if (status !== 'online' && status !== 'starting' && status !== 'closing') {
		updateServerStats(server.id, offlineServerStats());
	}
};

export const startServer = async (context: ServerControlContext): Promise<boolean> => {
	const { server, javaExecutable, setServerStatus, updateServerStats } = context;
	cancelBootRecovery(server.id);
	setServerStatus(server.id, 'starting');
	updateServerStats(server.id, startingServerStats());
	const events = await watchRuntimeState(server.directory);
	try {
		await invoke('start_server', {
			directory: server.directory,
			javaExecutable,
		});
		// Leave the server in `starting`; the app-wide ServerRuntimeMonitor (or the
		// open server detail page) flips it to `online` once the process actually
		// reports ready, or to `crashed`/`offline` if it never comes up.
		return true;
	} catch (err) {
		toast.error(getErrorMessage(err, 'Failed to start server.'));
		await refreshStatus(context, events);
		return false;
	} finally {
		events.stop();
	}
};

/**
 * Requests a graceful stop. The backend only *sends* the stop, so the status
 * stays `closing` until the `offline` event arrives once the process has exited.
 */
export const stopServer = async (context: ServerControlContext): Promise<boolean> => {
	// Crashed and waiting to be retried: there's no process to stop.
	if (cancelBootRecovery(context.server.id)) {
		context.setServerStatus(context.server.id, 'offline');
		context.updateServerStats(context.server.id, offlineServerStats());
		return true;
	}
	context.setServerStatus(context.server.id, 'closing');
	const events = await watchRuntimeState(context.server.directory);
	try {
		await invoke('stop_server', { directory: context.server.directory });
		return true;
	} catch (err) {
		toast.error(getErrorMessage(err, 'Failed to stop server.'));
		await refreshStatus(context, events);
		return false;
	} finally {
		events.stop();
	}
};

export const forceKillServer = async (context: ServerControlContext): Promise<boolean> => {
	const { server, setServerStatus, updateServerStats } = context;
	cancelBootRecovery(server.id);
	setServerStatus(server.id, 'closing');
	const events = await watchRuntimeState(server.directory);
	try {
		await invoke('force_kill_server', { directory: server.directory });
		setServerStatus(server.id, 'offline');
		updateServerStats(server.id, offlineServerStats());
		return true;
	} catch (err) {
		toast.error(getErrorMessage(err, 'Failed to force kill server process.'));
		await refreshStatus(context, events);
		return false;
	} finally {
		events.stop();
	}
};

/**
 * Manually parks an online, non-proxy server in sleep mode right now, bypassing
 * the per-server auto-sleep toggle (a manual request always wins). Leaves status
 * `closing`; the authoritative `server-runtime-state` event (sleeping, or offline
 * if the server couldn't be spawned into sleep mode) corrects it once the process
 * actually exits.
 */
export const sleepServer = async (context: ServerControlContext): Promise<boolean> => {
	const { server, setServerStatus } = context;
	setServerStatus(server.id, 'closing');
	const events = await watchRuntimeState(server.directory);
	try {
		await invoke('sleep_server', { directory: server.directory });
		return true;
	} catch (err) {
		toast.error(getErrorMessage(err, 'Failed to put server to sleep.'));
		await refreshStatus(context, events);
		return false;
	} finally {
		events.stop();
	}
};

export const restartServer = async (context: ServerControlContext): Promise<boolean> => {
	const { server, javaExecutable, setServerStatus } = context;
	cancelBootRecovery(server.id);
	setServerStatus(server.id, 'closing');
	const events = await watchRuntimeState(server.directory);
	try {
		// The backend stops, waits for exit, then starts again; authoritative state
		// transitions arrive via the `server-runtime-state` event.
		await invoke('restart_server', { directory: server.directory, javaExecutable });
		return true;
	} catch (err) {
		toast.error(getErrorMessage(err, 'Failed to restart server.'));
		await refreshStatus(context, events);
		return false;
	} finally {
		events.stop();
	}
};

/**
 * Resolve once a server actually reaches the backend `online` (or adopted
 * `running-external`) state, or after `timeoutMs`. This is universal — it works
 * for every provider, including ones that don't answer a status ping, because it
 * relies on the supervisor's authoritative port-based detection.
 */
export const waitForServerReady = async (
	server: Pick<Server, 'directory'>,
	options?: { timeoutMs?: number; pollMs?: number },
): Promise<boolean> => {
	const timeoutMs = options?.timeoutMs ?? 120_000;
	const pollMs = options?.pollMs ?? 1500;
	const startedAt = Date.now();

	while (Date.now() - startedAt < timeoutMs) {
		try {
			const state = await getServerRuntimeState(server.directory);
			if (state === 'online' || state === 'running-external') return true;
		} catch {
			// Backend not ready yet; keep polling.
		}
		await delay(pollMs);
	}

	return false;
};

/** A minute past the backend's stop limit. */
const STOP_WAIT_MS = 6 * 60_000;

/**
 * Resolve once a server's process is actually gone (`offline` or `crashed`), or
 * `false` after `timeoutMs`. The backend gives a stop 5 minutes to save before it
 * force kills the server, so the default outlasts that.
 */
export const waitForServerStopped = async (
	server: Pick<Server, 'directory'>,
	options?: { timeoutMs?: number; pollMs?: number },
): Promise<boolean> => {
	const timeoutMs = options?.timeoutMs ?? STOP_WAIT_MS;
	const pollMs = options?.pollMs ?? 500;
	const startedAt = Date.now();

	while (Date.now() - startedAt < timeoutMs) {
		try {
			const state = await getServerRuntimeState(server.directory);
			if (state === 'offline' || state === 'crashed') return true;
		} catch {
			// Keep polling.
		}
		await delay(pollMs);
	}

	return false;
};
