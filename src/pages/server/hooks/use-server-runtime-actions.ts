import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import type { Server, ServerStatus } from '@/data/servers';
import { getStatusAfterFailure } from '@/lib/server-controls';
import { getErrorMessage } from '@/lib/utils';
import { cancelBootRecovery, createStartRecovery } from '@/lib/server-start-recovery';
import { isStopCommand } from '../server-utils';
import type { RuntimeState } from './server-runtime-state';

type Args = {
	server: Server | undefined;
	serverId: string;
	isBusy: boolean;
	setIsBusy: React.Dispatch<React.SetStateAction<boolean>>;
	terminalInput: string;
	setTerminalInput: React.Dispatch<React.SetStateAction<string>>;
	setServerStatus: (id: string, status: ServerStatus) => void;
	appendTerminalLine: (line: string) => void;
	runtimeRef: React.MutableRefObject<RuntimeState>;
	/** Resolves (or offers to download) Java. `null` when the user cancelled. */
	acquireJava: () => Promise<{ executablePath: string; majorVersion: number | null } | null>;
	appendResolvedStartCommand: (javaExecutable: string) => Promise<void>;
	/** Drops a boot-crash retry that hasn't started the server yet; `false` if there is none. */
	cancelPendingRetry: () => boolean;
	setOfflineState: () => void;
	setStartingState: () => void;
	showError: (error: unknown, fallback: string) => string;
	startWithJava: (javaExecutable: string) => Promise<void>;
	syncServerContents: () => Promise<void>;
};

/** The user's start, stop, sleep, restart, force-kill and console command actions. */
export const useServerRuntimeActions = ({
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
}: Args) => {
	const serverDirectory = server?.directory;
	const serverStatus = server?.status;

	/** After a refused or cancelled command, shows what the backend says the server is doing. */
	const showBackendStatus = React.useCallback(
		async (eventsBefore: number) => {
			if (!serverDirectory) return;
			const run = runtimeRef.current;
			const seen = run.stateEvents;
			// `serverStatus` is the one from before the command, out of date after an event.
			const status = await getStatusAfterFailure(
				serverDirectory,
				seen === eventsBefore ? (serverStatus ?? 'offline') : null,
			);
			// A runtime event that arrived meanwhile is newer than this answer.
			if (status === null || run.stateEvents !== seen) return;
			if (status === 'online' || status === 'starting' || status === 'closing') {
				setServerStatus(serverId, status);
				return;
			}
			setOfflineState();
			if (status !== 'offline') setServerStatus(serverId, status);
		},
		[runtimeRef, serverDirectory, serverId, serverStatus, setOfflineState, setServerStatus],
	);

	const handleStart = React.useCallback(async () => {
		if (!serverDirectory) return;
		if (isBusy) return;

		setIsBusy(true);
		cancelBootRecovery(serverId);
		setStartingState();
		appendTerminalLine('[system] Starting server...');
		const eventsBefore = runtimeRef.current.stateEvents;

		try {
			const java = await acquireJava();
			if (!java) {
				appendTerminalLine('[system] Start cancelled: no Java runtime available.');
				await showBackendStatus(eventsBefore);
				return;
			}

			runtimeRef.current.recovery = createStartRecovery(java.executablePath, java.majorVersion);
			await startWithJava(java.executablePath);
			await syncServerContents();
		} catch (err) {
			const message = showError(err, 'Failed to start server.');
			appendTerminalLine(`[system] ${message}`);
			await showBackendStatus(eventsBefore);
		} finally {
			setIsBusy(false);
		}
	}, [
		acquireJava,
		appendTerminalLine,
		isBusy,
		runtimeRef,
		serverDirectory,
		serverId,
		setIsBusy,
		setStartingState,
		showBackendStatus,
		showError,
		startWithJava,
		syncServerContents,
	]);

	const handleStop = React.useCallback(async () => {
		if (!serverDirectory) return;
		if (isBusy) return;
		if (cancelPendingRetry()) return;

		setIsBusy(true);
		setServerStatus(serverId, 'closing');
		appendTerminalLine('[system] Stopping server...');
		const eventsBefore = runtimeRef.current.stateEvents;

		// The supervisor detects the actual exit and emits `offline`.
		try {
			await invoke('stop_server', { directory: serverDirectory });
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to stop server.');
			appendTerminalLine(`[system] ${message}`);
			await showBackendStatus(eventsBefore);
		} finally {
			setIsBusy(false);
		}
	}, [
		appendTerminalLine,
		cancelPendingRetry,
		isBusy,
		runtimeRef,
		serverDirectory,
		serverId,
		setIsBusy,
		setServerStatus,
		showBackendStatus,
	]);

	const handleSleep = React.useCallback(async () => {
		if (!serverDirectory) return;
		if (isBusy) return;

		setIsBusy(true);
		setServerStatus(serverId, 'closing');
		appendTerminalLine('[system] Putting server to sleep...');
		const eventsBefore = runtimeRef.current.stateEvents;

		try {
			await invoke('sleep_server', { directory: serverDirectory });
			// Leave the status `closing`; the `server-runtime-state` event (sleeping,
			// or offline if sleep mode failed to start) corrects it once the process
			// actually exits.
		} catch (err) {
			const message = showError(err, 'Failed to put server to sleep.');
			appendTerminalLine(`[system] ${message}`);
			await showBackendStatus(eventsBefore);
		} finally {
			setIsBusy(false);
		}
	}, [
		appendTerminalLine,
		isBusy,
		runtimeRef,
		serverDirectory,
		serverId,
		setIsBusy,
		setServerStatus,
		showBackendStatus,
		showError,
	]);

	const handleRestart = React.useCallback(async () => {
		if (!serverDirectory) return;
		if (isBusy) return;

		setIsBusy(true);
		cancelBootRecovery(serverId);
		setServerStatus(serverId, 'closing');
		appendTerminalLine('[system] Restarting server...');
		const eventsBefore = runtimeRef.current.stateEvents;

		try {
			const java = await acquireJava();
			if (!java) {
				appendTerminalLine('[system] Restart cancelled: no Java runtime available.');
				await showBackendStatus(eventsBefore);
				return;
			}

			runtimeRef.current.recovery = createStartRecovery(java.executablePath, java.majorVersion);
			await appendResolvedStartCommand(java.executablePath);
			// The backend stops, waits for exit, then starts; events do the rest.
			await invoke('restart_server', { directory: serverDirectory, javaExecutable: java.executablePath });
		} catch (err) {
			const message = showError(err, 'Failed to restart server.');
			appendTerminalLine(`[system] ${message}`);
			await showBackendStatus(eventsBefore);
		} finally {
			setIsBusy(false);
		}
	}, [
		acquireJava,
		appendResolvedStartCommand,
		appendTerminalLine,
		isBusy,
		runtimeRef,
		serverDirectory,
		serverId,
		setIsBusy,
		setServerStatus,
		showBackendStatus,
		showError,
	]);

	const handleForceKill = React.useCallback(async () => {
		if (!serverDirectory) return;
		if (isBusy) return;
		if (cancelPendingRetry()) return;

		setIsBusy(true);
		setServerStatus(serverId, 'closing');
		appendTerminalLine('[system] Force killing server process...');
		const eventsBefore = runtimeRef.current.stateEvents;

		try {
			const message = await invoke<string>('force_kill_server', { directory: serverDirectory });
			appendTerminalLine(`[system] ${message}`);
		} catch (err) {
			const message = showError(err, 'Failed to force kill server process.');
			appendTerminalLine(`[system] ${message}`);
			// The server is still there when the kill was denied.
			await showBackendStatus(eventsBefore);
		} finally {
			setIsBusy(false);
		}
	}, [
		appendTerminalLine,
		cancelPendingRetry,
		isBusy,
		runtimeRef,
		serverDirectory,
		serverId,
		setIsBusy,
		setServerStatus,
		showBackendStatus,
		showError,
	]);

	const handleTerminalCommandSubmit = React.useCallback(
		async (event: React.FormEvent<HTMLFormElement>) => {
			event.preventDefault();
			if (!serverDirectory) return;
			if (serverStatus === 'offline' || serverStatus === 'closing' || isBusy) return;

			const command = terminalInput.trim();
			if (!command) return;

			setTerminalInput('');
			appendTerminalLine(`> ${command}`);
			const eventsBefore = runtimeRef.current.stateEvents;

			const stops = isStopCommand(command, server?.provider);
			if (stops) {
				if (cancelPendingRetry()) return;
				setServerStatus(serverId, 'closing');
			}

			try {
				await invoke('send_server_command', {
					directory: serverDirectory,
					command,
				});
			} catch (err) {
				const message = showError(err, 'Failed to send command.');
				appendTerminalLine(`[system] ${message}`);
				if (stops) await showBackendStatus(eventsBefore);
			}
		},
		[
			appendTerminalLine,
			cancelPendingRetry,
			isBusy,
			runtimeRef,
			server?.provider,
			serverDirectory,
			serverStatus,
			serverId,
			setServerStatus,
			setTerminalInput,
			showBackendStatus,
			showError,
			terminalInput,
		],
	);

	return {
		handleStart,
		handleStop,
		handleSleep,
		handleRestart,
		handleForceKill,
		handleTerminalCommandSubmit,
	};
};
