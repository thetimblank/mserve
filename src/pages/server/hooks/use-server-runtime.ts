import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import type { Server, ServerStatus, ServerUpdate } from '@/data/servers';
import { getErrorMessage } from '@/lib/utils';
import {
	mapRuntimeStateToStatus,
	mapSampleToStats,
	offlineServerStats,
	startingServerStats,
} from '@/lib/server-telemetry';
import { useUser } from '@/data/user';
import { useJavaRuntimes } from '@/data/java-runtimes';
import { useJavaDownload } from '@/data/java-download';
import { resolveServerJavaExecutable } from '@/lib/java-resolution';
import { resolveLaunchJavaFields } from '@/lib/pending-settings';
import { setServerJavaInstallation } from '@/lib/java-runtime-service';
import { scanServerContents } from '@/lib/server-contents';
import {
	cancelBootRecovery,
	createStartRecovery,
	hasFlaggedBootFailure,
	noteRecoveryOnline,
	recoverFromBootCrash,
} from '@/lib/server-start-recovery';
import { type CrashInfo, type ServerRuntimeSnapshot, type ServerRuntimeStateEvent } from '../server-types';
import { claimServerRuntime, releaseServerRuntime } from '@/lib/server-runtime-registry';
import { initialRuntimeState, type RuntimeState } from './server-runtime-state';
import { useServerRuntimeActions } from './use-server-runtime-actions';
import { useServerOutput, useServerTelemetry } from './use-server-runtime-feeds';

type Args = {
	server: Server | undefined;
	serverId: string;
	isBusy: boolean;
	setIsBusy: React.Dispatch<React.SetStateAction<boolean>>;
	terminalInput: string;
	setTerminalInput: React.Dispatch<React.SetStateAction<string>>;
	setErrorMessage: React.Dispatch<React.SetStateAction<string | null>>;
	setServerStatus: (id: string, status: ServerStatus) => void;
	updateServer: (id: string, update: ServerUpdate) => void;
	updateServerStats: (id: string, stats: Partial<Server['stats']>) => void;
	appendTerminalLine: (line: string) => void;
};

/**
 * The server page's runtime loop: terminal output, authoritative lifecycle and
 * telemetry for the open server, and the user's start/stop/restart actions.
 * Start-failure recovery is shared with the app-wide monitor
 * (`lib/server-start-recovery`); automatic backups run in the backend supervisor.
 */
export const useServerRuntime = ({
	server,
	serverId,
	isBusy,
	setIsBusy,
	terminalInput,
	setTerminalInput,
	setErrorMessage,
	setServerStatus,
	updateServer,
	updateServerStats,
	appendTerminalLine,
}: Args) => {
	const { user } = useUser();
	const { waitForRuntimes } = useJavaRuntimes();
	const { ensureJava } = useJavaDownload();
	const runtimeRef = React.useRef<RuntimeState>(initialRuntimeState());
	const serverDirectory = server?.directory;
	const [lastCrash, setLastCrash] = React.useState<CrashInfo | null>(null);

	// Latest values for the event listeners, so they don't re-subscribe (and
	// miss events) whenever the server's config or stats change.
	const serverRef = React.useRef(server);
	serverRef.current = server;
	const recoveryEnvRef = React.useRef({ globalDefault: user.java_installation_default, waitForRuntimes, ensureJava });
	recoveryEnvRef.current = { globalDefault: user.java_installation_default, waitForRuntimes, ensureJava };

	const showError = React.useCallback(
		(error: unknown, fallback: string) => {
			const message = getErrorMessage(error, fallback);
			setErrorMessage(message);
			toast.error(message);
			return message;
		},
		[setErrorMessage],
	);

	const appendResolvedStartCommand = React.useCallback(
		async (javaExecutable: string) => {
			if (!serverDirectory) return;

			try {
				const command = await invoke<string>('get_server_start_command', {
					directory: serverDirectory,
					javaExecutable,
				});
				appendTerminalLine(`[system] Running: ${command}`);
			} catch (error) {
				const message = getErrorMessage(error, 'Failed to resolve start command.');
				appendTerminalLine(`[system] ${message}`);
			}
		},
		[appendTerminalLine, serverDirectory],
	);

	const setOfflineState = React.useCallback(() => {
		setServerStatus(serverId, 'offline');
		runtimeRef.current.startAt = null;
		updateServerStats(serverId, offlineServerStats());
	}, [serverId, setServerStatus, updateServerStats]);

	/** Drops a boot-crash retry that hasn't started the server yet; `false` if there is none. */
	const cancelPendingRetry = React.useCallback(() => {
		if (!cancelBootRecovery(serverId)) return false;
		setOfflineState();
		appendTerminalLine('[system] Start cancelled.');
		return true;
	}, [appendTerminalLine, serverId, setOfflineState]);

	/** Like {@link setOfflineState} but parks the server in the `crashed` status
	 * and records the crash details for the crash panel. */
	const setCrashedState = React.useCallback(
		(crash: CrashInfo) => {
			setServerStatus(serverId, 'crashed');
			runtimeRef.current.startAt = null;
			updateServerStats(serverId, offlineServerStats());
			setLastCrash(crash);
		},
		[serverId, setServerStatus, updateServerStats],
	);

	/** Clears the crash panel (user dismissed it) without changing status. */
	const dismissCrash = React.useCallback(() => setLastCrash(null), []);

	const setStartingState = React.useCallback(() => {
		runtimeRef.current.startAt = new Date();
		updateServerStats(serverId, { ...startingServerStats(), uptime: runtimeRef.current.startAt });
		setServerStatus(serverId, 'starting');
	}, [serverId, setServerStatus, updateServerStats]);

	// Resolves an installed compatible Java, or offers to download the
	// recommended one. Returns `null` when the user cancelled the download.
	const acquireJava = React.useCallback(async (): Promise<{
		executablePath: string;
		majorVersion: number | null;
	} | null> => {
		// The start applies pending settings first, so pick for those.
		const launch = await resolveLaunchJavaFields({
			provider: server?.provider,
			java_installation: server?.java_installation,
			file: server?.file,
			directory: server?.directory,
		});
		const resolution = resolveServerJavaExecutable({
			provider: launch.provider,
			javaInstallation: launch.java_installation,
			globalDefault: user.java_installation_default,
			runtimes: await waitForRuntimes(),
		});
		if (resolution.status === 'resolved') {
			return { executablePath: resolution.executablePath, majorVersion: resolution.majorVersion };
		}
		const runtime = await ensureJava(resolution.requirement.recommendedMajor);
		return runtime ? { executablePath: runtime.executablePath, majorVersion: runtime.majorVersion } : null;
	}, [
		ensureJava,
		server?.directory,
		server?.file,
		server?.java_installation,
		server?.provider,
		user.java_installation_default,
		waitForRuntimes,
	]);

	const startWithJava = React.useCallback(
		async (javaExecutable: string) => {
			if (!serverDirectory) return;
			await appendResolvedStartCommand(javaExecutable);
			await invoke('start_server', { directory: serverDirectory, javaExecutable });
		},
		[appendResolvedStartCommand, serverDirectory],
	);

	const syncServerContents = React.useCallback(async () => {
		if (!serverDirectory || !serverId) return;
		try {
			updateServer(serverId, await scanServerContents(serverDirectory));
		} catch {}
	}, [serverDirectory, serverId, updateServer]);

	React.useEffect(() => {
		setErrorMessage(null);
		runtimeRef.current = initialRuntimeState();
	}, [serverId, setErrorMessage]);

	// Claim this server while the detail page is open so the app-wide
	// ServerRuntimeMonitor defers its lifecycle handling to this richer loop.
	React.useEffect(() => {
		if (!serverId) return;
		claimServerRuntime(serverId);
		return () => releaseServerRuntime(serverId);
	}, [serverId]);

	React.useEffect(() => {
		void syncServerContents();
	}, [syncServerContents]);

	// Sync initial state once (covers opening the page on an already-running or
	// externally-running server). A lifecycle event that lands first is newer.
	React.useEffect(() => {
		if (!serverDirectory || !serverId) return;
		let active = true;
		const run = runtimeRef.current;
		const seen = run.stateEvents;
		void (async () => {
			try {
				const snapshot = await invoke<ServerRuntimeSnapshot>('get_server_runtime', {
					directory: serverDirectory,
				});
				if (!active || run.stateEvents !== seen) return;
				setServerStatus(serverId, mapRuntimeStateToStatus(snapshot.state));
				if (snapshot.serverPort != null && snapshot.serverPort !== serverRef.current?.telemetry_port) {
					updateServer(serverId, { telemetry_port: snapshot.serverPort });
				}
				if (snapshot.state === 'online' || snapshot.state === 'running-external') {
					runtimeRef.current.recovery.everRunning = true;
					if (!runtimeRef.current.startAt) {
						runtimeRef.current.startAt = snapshot.startedAt ? new Date(snapshot.startedAt) : new Date();
					}
				}
				if (snapshot.sample) {
					updateServerStats(
						serverId,
						mapSampleToStats(snapshot.sample, { fallbackUptime: runtimeRef.current.startAt }),
					);
				}
			} catch {}
		})();
		return () => {
			active = false;
		};
	}, [serverDirectory, serverId, setServerStatus, updateServer, updateServerStats]);

	useServerOutput({ serverDirectory, serverId, serverRef, runtimeRef, appendTerminalLine });

	React.useEffect(() => {
		if (!serverDirectory || !serverId) return;

		let unlisten: UnlistenFn | null = null;
		let active = true;
		// A recovery the app-wide monitor began before this page opened isn't ours.
		let handledCrash = false;

		const handleCrash = async (exitCode: number | null, stderrTail: string[]) => {
			handledCrash = true;
			const current = serverRef.current;
			const { recovery } = runtimeRef.current;
			// Only a retry continues this cycle; any other start begins a new one.
			runtimeRef.current.recovery = createStartRecovery();
			const outcome = current
				? await recoverFromBootCrash(recovery, current, {
						...recoveryEnvRef.current,
						updateServer,
						report: (message) => appendTerminalLine(`[system] ${message}`),
					})
				: ({ kind: 'none' } as const);
			if (!active || outcome.kind === 'cancelled') return;

			if (outcome.kind === 'retry') {
				runtimeRef.current.recovery = recovery;
				setStartingState();
				try {
					await startWithJava(outcome.executablePath);
				} catch (err) {
					setOfflineState();
					appendTerminalLine(`[system] ${getErrorMessage(err, 'Failed to start the server again.')}`);
				}
				return;
			}

			runtimeRef.current.recovery = createStartRecovery();
			if (outcome.kind === 'failed') {
				appendTerminalLine(`[system] ${outcome.message}`);
				setErrorMessage(outcome.message);
				toast.error(outcome.message);
			}
			appendTerminalLine(
				exitCode != null ? `[system] Server crashed (exit code ${exitCode}).` : '[system] Server crashed.',
			);
			setCrashedState({ exitCode, stderrTail, at: new Date() });
		};

		listen<ServerRuntimeStateEvent>('server-runtime-state', (event) => {
			if (!active) return;
			if (event.payload.directory !== serverDirectory) return;
			const { state, exitCode, startedAt, serverPort, stderrTail } = event.payload;
			runtimeRef.current.stateEvents += 1;
			cancelBootRecovery(serverId);

			// The supervisor knows the port the server is actually bound to (it may
			// have been reassigned on start when the configured one was taken).
			if (serverPort != null && serverPort !== serverRef.current?.telemetry_port) {
				updateServer(serverId, { telemetry_port: serverPort });
			}

			if (state === 'online' || state === 'running-external') {
				const current = serverRef.current;
				const pinned = current ? noteRecoveryOnline(runtimeRef.current.recovery, current) : null;
				setLastCrash(null);
				if (!runtimeRef.current.startAt) {
					runtimeRef.current.startAt = startedAt ? new Date(startedAt) : new Date();
				}
				setServerStatus(serverId, 'online');
				updateServerStats(serverId, { online: true, uptime: runtimeRef.current.startAt });

				// The current Java worked after a step-down: pin it.
				if (pinned) {
					void setServerJavaInstallation(serverDirectory, pinned)
						.then(() => {
							updateServer(serverId, { java_installation: pinned });
							appendTerminalLine('[system] Saved this Java version for the server.');
						})
						.catch(() => {});
				}
				return;
			}

			if (state === 'starting') {
				// A start this page didn't make (auto-restart, sleep wake) is a new cycle.
				if (runtimeRef.current.recovery.everRunning) runtimeRef.current.recovery = createStartRecovery();
				if (!runtimeRef.current.startAt) runtimeRef.current.startAt = new Date();
				setLastCrash(null);
				setServerStatus(serverId, 'starting');
				return;
			}

			if (state === 'stopping') {
				setServerStatus(serverId, 'closing');
				return;
			}

			if (state === 'sleeping') {
				// The process is down but mserve holds the port with a wake listener.
				runtimeRef.current.recovery = createStartRecovery();
				runtimeRef.current.startAt = null;
				setServerStatus(serverId, 'sleeping');
				updateServerStats(serverId, offlineServerStats());
				return;
			}

			// Backend auto-restart (with crash-loop guarding) lives in the Rust
			// supervisor, so it keeps working with the app window closed. The page
			// only reflects the resulting state and recovers boot failures.
			if (state === 'crashed' || hasFlaggedBootFailure(runtimeRef.current.recovery, event.payload)) {
				void handleCrash(exitCode, stderrTail ?? []);
				return;
			}

			runtimeRef.current.recovery = createStartRecovery();
			setOfflineState();
		})
			.then((cleanup) => {
				if (!active) {
					cleanup();
					return;
				}
				unlisten = cleanup;
			})
			.catch(() => {});

		return () => {
			active = false;
			if (unlisten) unlisten();
			// Nothing restarts the server once its page is gone, so show the crash.
			if (handledCrash && cancelBootRecovery(serverId)) {
				setServerStatus(serverId, 'crashed');
				updateServerStats(serverId, offlineServerStats());
			}
		};
	}, [
		appendTerminalLine,
		serverDirectory,
		serverId,
		setCrashedState,
		setErrorMessage,
		setOfflineState,
		setServerStatus,
		setStartingState,
		startWithJava,
		updateServer,
		updateServerStats,
	]);

	useServerTelemetry({ serverDirectory, serverId, runtimeRef, updateServerStats });

	const actions = useServerRuntimeActions({
		server,
		serverId,
		isBusy,
		setIsBusy,
		terminalInput,
		setTerminalInput,
		setServerStatus,
		appendTerminalLine,
		runtimeRef,
		acquireJava,
		appendResolvedStartCommand,
		cancelPendingRetry,
		setOfflineState,
		setStartingState,
		showError,
		startWithJava,
		syncServerContents,
	});

	return {
		syncServerContents,
		...actions,
		lastCrash,
		dismissCrash,
	};
};
