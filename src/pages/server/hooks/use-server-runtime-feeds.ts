import React from 'react';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type { Server } from '@/data/servers';
import { stripAnsi } from '@/lib/utils';
import { mapSampleToStats } from '@/lib/server-telemetry';
import { noteRecoveryOutput } from '@/lib/server-start-recovery';
import { type ServerOutputEvent, type ServerTelemetryEvent } from '../server-types';
import type { RuntimeState } from './server-runtime-state';

type ServerOutputArgs = {
	serverDirectory: string | undefined;
	serverId: string;
	serverRef: React.MutableRefObject<Server | undefined>;
	runtimeRef: React.MutableRefObject<RuntimeState>;
	appendTerminalLine: (line: string) => void;
};

/** Console output: terminal display + flagging boot-failure causes. */
export const useServerOutput = ({
	serverDirectory,
	serverId,
	serverRef,
	runtimeRef,
	appendTerminalLine,
}: ServerOutputArgs) => {
	React.useEffect(() => {
		if (!serverDirectory) return;
		if (!serverId) return;

		let unlisten: UnlistenFn | null = null;
		let active = true;

		listen<ServerOutputEvent>('server-output', (event) => {
			if (!active) return;
			if (event.payload.directory !== serverDirectory) return;
			const stream = event.payload.stream;

			// Lines the backend writes to explain its own actions (sleep, wake,
			// auto backups, port changes).
			if (stream === 'system') {
				appendTerminalLine(`[system] ${event.payload.line}`);
				return;
			}
			if (stream !== 'stdout' && stream !== 'stderr') return;

			const cleaned = stripAnsi(event.payload.line);
			const dedupeKey = `${stream}:${cleaned}`;
			const now = Date.now();
			if (runtimeRef.current.lastOutputKey === dedupeKey && now - runtimeRef.current.lastOutputAt < 250) {
				return;
			}

			runtimeRef.current.lastOutputKey = dedupeKey;
			runtimeRef.current.lastOutputAt = now;

			const current = serverRef.current;
			if (current) noteRecoveryOutput(runtimeRef.current.recovery, current, cleaned);

			if (!cleaned) {
				return;
			}

			appendTerminalLine(`[${stream}] ${cleaned}`);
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
			if (unlisten) {
				unlisten();
			}
		};
	}, [appendTerminalLine, runtimeRef, serverDirectory, serverId, serverRef]);
};

type ServerTelemetryArgs = {
	serverDirectory: string | undefined;
	serverId: string;
	runtimeRef: React.MutableRefObject<RuntimeState>;
	updateServerStats: (id: string, stats: Partial<Server['stats']>) => void;
};

/** Live telemetry → stats. */
export const useServerTelemetry = ({
	serverDirectory,
	serverId,
	runtimeRef,
	updateServerStats,
}: ServerTelemetryArgs) => {
	React.useEffect(() => {
		if (!serverDirectory || !serverId) return;

		let unlisten: UnlistenFn | null = null;
		let active = true;

		listen<ServerTelemetryEvent>('server-telemetry', (event) => {
			if (!active) return;
			if (event.payload.directory !== serverDirectory) return;
			updateServerStats(
				serverId,
				mapSampleToStats(event.payload.sample, { fallbackUptime: runtimeRef.current.startAt }),
			);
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
		};
	}, [runtimeRef, serverDirectory, serverId, updateServerStats]);
};
