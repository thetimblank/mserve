import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import type { Server } from '@/data/servers';
import { invokeMock, emitTauriEvent, mockInvoke } from '@/test/tauri-mock';
import { createProvider } from '@/lib/server-provider';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';

// The runtime hook leans on three context providers + the toast lib. Mock them
// so the hook can be driven in isolation by emitted backend events.
vi.mock('@/data/user', () => ({ useUser: () => ({ user: { java_installation_default: '' } }) }));
const java = vi.hoisted(() => {
	const runtime = (majorVersion: number) =>
		({ executablePath: `C:/jdk${majorVersion}/bin/java.exe`, majorVersion }) as JavaRuntimeInfo;
	const scanned = { runtimes: [runtime(21)], waitForRuntimes: async () => [runtime(21)] };
	return { runtime, scanned, context: scanned, ensureJava: vi.fn() };
});
vi.mock('@/data/java-runtimes', () => ({ useJavaRuntimes: () => java.context }));
vi.mock('@/data/java-download', () => ({ useJavaDownload: () => ({ ensureJava: java.ensureJava }) }));
vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

import { useServerRuntime } from './use-server-runtime';
import { useServerUiState } from './use-server-ui-state';

const DIR = 'C:/servers/survival';

const makeServer = (over: Partial<Server> = {}): Server =>
	({
		id: 'srv-1',
		name: 'survival',
		directory: DIR,
		file: 'server.jar',
		status: 'offline',
		ram: 4,
		storage_limit: 200,
		auto_backup: [],
		auto_backup_interval: 120,
		auto_restart: false,
		java_installation: '',
		custom_flags: ['--nogui'],
		provider: createProvider('paper', { minecraft_version: '1.21', provider_version: '100' }),
		telemetry_host: '127.0.0.1',
		telemetry_port: 25565,
		created_at: new Date().toISOString(),
		backups: [],
		datapacks: [],
		worlds: [],
		plugins: [],
		stats: {} as Server['stats'],
		...over,
	}) as Server;

const renderRuntime = (server: Server) => {
	const spies = {
		setIsBusy: vi.fn(),
		setTerminalInput: vi.fn(),
		setErrorMessage: vi.fn(),
		setServerStatus: vi.fn(),
		updateServer: vi.fn(),
		updateServerStats: vi.fn(),
		appendTerminalLine: vi.fn(),
	};
	const utils = renderHook(() =>
		useServerRuntime({
			server,
			serverId: server.id,
			isBusy: false,
			terminalInput: '',
			...spies,
		}),
	);
	return { ...utils, spies };
};

afterEach(() => {
	vi.clearAllMocks();
	java.context = java.scanned;
});

describe('useServerRuntime — event-driven lifecycle', () => {
	it('marks the server online on a runtime-state online event', async () => {
		// Let the listen() subscriptions register first.
		mockInvoke('get_server_runtime', () => ({ state: 'offline' }));
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));
		const { spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_server_runtime', expect.anything()));

		await act(async () => {
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'online',
				pid: 123,
				startedAt: new Date().toISOString(),
				exitCode: null,
				stderrTail: [],
			});
		});

		expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'online');
		expect(spies.updateServerStats).toHaveBeenCalledWith('srv-1', expect.objectContaining({ online: true }));
	});

	it('maps a telemetry event onto server stats', async () => {
		const { spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			emitTauriEvent('server-telemetry', {
				directory: DIR,
				sample: {
					timestamp: 0,
					online: true,
					playersOnline: 4,
					playersMax: 20,
					serverVersion: '1.21',
					providerVersion: '100',
					tps: 19.8,
					ramUsed: 60,
					cpuUsed: 12,
					uptime: null,
				},
			});
		});

		expect(spies.updateServerStats).toHaveBeenCalledWith(
			'srv-1',
			expect.objectContaining({ players_online: 4, tps: 19.8, ram_used: 60 }),
		);
	});

	it('reports a crash and enters the crashed status', async () => {
		const { result, spies } = renderRuntime(makeServer({ auto_restart: false }));
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'crashed',
				pid: null,
				startedAt: null,
				exitCode: 1,
				stderrTail: ['java.lang.OutOfMemoryError'],
			});
		});

		await waitFor(() =>
			expect(spies.appendTerminalLine).toHaveBeenCalledWith(expect.stringContaining('crashed')),
		);
		expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'crashed');
		// Crash details (exit code + stderr tail) are exposed for the crash panel.
		await waitFor(() => expect(result.current.lastCrash).not.toBeNull());
		expect(result.current.lastCrash?.exitCode).toBe(1);
		expect(result.current.lastCrash?.stderrTail).toEqual(['java.lang.OutOfMemoryError']);
	});

	it('does NOT auto-restart on crash — that now lives in the backend supervisor', async () => {
		mockInvoke('start_server', () => undefined);
		// With auto_restart on, the page must leave the restart to the backend.
		const { spies } = renderRuntime(makeServer({ auto_restart: true }));
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());
		invokeMock.mockClear();

		await act(async () => {
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'crashed',
				pid: null,
				startedAt: null,
				exitCode: 1,
				stderrTail: [],
			});
		});

		await waitFor(() => expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'crashed'));
		expect(invokeMock).not.toHaveBeenCalledWith('start_server', expect.anything());
	});

	it('ignores events for a different server directory', async () => {
		const { spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());
		spies.setServerStatus.mockClear();

		await act(async () => {
			emitTauriEvent('server-runtime-state', {
				directory: 'C:/servers/OTHER',
				state: 'online',
				pid: 1,
				startedAt: null,
				exitCode: null,
				stderrTail: [],
			});
		});

		expect(spies.setServerStatus).not.toHaveBeenCalled();
	});

	it("switches an unsupported '--nogui' to bare 'nogui' on a boot crash and retries once", async () => {
		mockInvoke('get_server_start_command', () => 'java -Xmx4G -jar server.jar --nogui');
		mockInvoke('start_server', () => undefined);
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));

		const { result, spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			await result.current.handleStart();
		});
		invokeMock.mockClear();

		// The jar rejects the flag, then dies without ever coming online.
		await act(async () => {
			emitTauriEvent('server-output', { directory: DIR, stream: 'stderr', line: 'Unrecognized option: --nogui' });
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'crashed',
				pid: null,
				startedAt: null,
				exitCode: 1,
				stderrTail: [],
			});
		});

		// The flag is rewritten to bare `nogui` in mserve.json + the local store,
		// and the server is started again rather than being surfaced as a crash.
		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith('set_server_custom_flags', {
				directory: DIR,
				customFlags: ['nogui'],
			}),
		);
		expect(spies.updateServer).toHaveBeenCalledWith('srv-1', { custom_flags: ['nogui'] });
		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith(
				'start_server',
				expect.objectContaining({ directory: DIR, javaExecutable: 'C:/jdk21/bin/java.exe' }),
			),
		);
		expect(spies.setServerStatus).not.toHaveBeenCalledWith('srv-1', 'crashed');
	});

	it('does not strip when the server has no --nogui flag to remove', async () => {
		mockInvoke('get_server_start_command', () => 'java -jar server.jar');
		mockInvoke('start_server', () => undefined);
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));

		const { result, spies } = renderRuntime(makeServer({ custom_flags: [] }));
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			await result.current.handleStart();
		});
		invokeMock.mockClear();

		await act(async () => {
			emitTauriEvent('server-output', { directory: DIR, stream: 'stderr', line: 'Unrecognized option: --nogui' });
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'crashed',
				pid: null,
				startedAt: null,
				exitCode: 1,
				stderrTail: [],
			});
		});

		await waitFor(() => expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'crashed'));
		expect(invokeMock).not.toHaveBeenCalledWith('set_server_custom_flags', expect.anything());
	});

	it('does not strip when the server only warns about --nogui and stays up', async () => {
		mockInvoke('get_server_start_command', () => 'java -jar server.jar --nogui');
		mockInvoke('start_server', () => undefined);
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));

		const { result, spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			await result.current.handleStart();
		});
		invokeMock.mockClear();

		await act(async () => {
			emitTauriEvent('server-output', { directory: DIR, stream: 'stderr', line: 'Unrecognized option: --nogui' });
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'online',
				pid: 123,
				startedAt: new Date().toISOString(),
				exitCode: null,
				stderrTail: [],
			});
		});

		expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'online');
		expect(invokeMock).not.toHaveBeenCalledWith('set_server_custom_flags', expect.anything());
	});

	it('handleStart resolves Java and invokes start_server', async () => {
		mockInvoke('get_server_start_command', () => 'java -Xmx4G -jar server.jar');
		mockInvoke('start_server', () => undefined);
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));

		const { result, spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			await result.current.handleStart();
		});

		expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'starting');
		expect(invokeMock).toHaveBeenCalledWith(
			'start_server',
			expect.objectContaining({ directory: DIR, javaExecutable: 'C:/jdk21/bin/java.exe' }),
		);
	});

	it('shows backend system lines in the terminal', async () => {
		const { spies } = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			emitTauriEvent('server-output', {
				directory: DIR,
				stream: 'system',
				line: 'Auto backup created (on close).',
			});
		});

		expect(spies.appendTerminalLine).toHaveBeenCalledWith('[system] Auto backup created (on close).');
	});

	it('keeps the error banner after a failed start', async () => {
		mockInvoke('get_server_start_command', () => 'java -jar server.jar');
		mockInvoke('start_server', () => {
			throw 'Port 25565 is already in use.';
		});
		const server = makeServer();
		const { result } = renderHook(() => {
			const ui = useServerUiState();
			const runtime = useServerRuntime({
				server,
				serverId: server.id,
				isBusy: ui.isBusy,
				setIsBusy: ui.setIsBusy,
				terminalInput: ui.terminalInput,
				setTerminalInput: ui.setTerminalInput,
				setErrorMessage: ui.setErrorMessage,
				setServerStatus: vi.fn(),
				updateServer: vi.fn(),
				updateServerStats: vi.fn(),
				appendTerminalLine: vi.fn(),
			});
			return { ui, runtime };
		});
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());

		await act(async () => {
			await result.current.runtime.handleStart();
		});

		expect(result.current.ui.errorMessage).toBe('Port 25565 is already in use.');
	});
});

describe('useServerRuntime — boot crash during the startup Java scan', () => {
	const emitState = (state: string) =>
		emitTauriEvent('server-runtime-state', {
			directory: DIR,
			state,
			pid: null,
			startedAt: null,
			exitCode: state === 'crashed' ? 1 : null,
			stderrTail: [],
		});

	/** A start the page didn't make dies on a wrong Java before the scan is done. */
	const crashDuringScan = async () => {
		let finishScan!: (runtimes: JavaRuntimeInfo[]) => void;
		const scan = new Promise<JavaRuntimeInfo[]>((resolve) => (finishScan = resolve));
		java.context = { runtimes: [], waitForRuntimes: () => scan };
		mockInvoke('start_server', () => undefined);

		const view = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());
		await act(async () => {
			emitState('starting');
			emitTauriEvent('server-output', {
				directory: DIR,
				stream: 'stderr',
				line: 'java.lang.UnsupportedClassVersionError: class file version 69.0',
			});
			emitState('crashed');
		});
		return {
			...view,
			finishScan: () => act(async () => finishScan([java.runtime(21), java.runtime(25)])),
		};
	};

	const startCalls = () => invokeMock.mock.calls.filter(([command]) => command === 'start_server');

	it('waits for the scan and retries on an installed Java', async () => {
		const { spies, finishScan } = await crashDuringScan();
		expect(java.ensureJava).not.toHaveBeenCalled();
		expect(spies.setServerStatus).not.toHaveBeenCalledWith('srv-1', 'crashed');

		await finishScan();

		expect(startCalls()).toEqual([
			['start_server', { directory: DIR, javaExecutable: 'C:/jdk25/bin/java.exe' }],
		]);
		expect(java.ensureJava).not.toHaveBeenCalled();
	});

	it.each(['handleStop', 'handleForceKill'] as const)('%s while waiting drops the retry', async (action) => {
		const { result, spies, finishScan } = await crashDuringScan();
		await act(async () => {
			await result.current[action]();
		});
		await finishScan();

		expect(startCalls()).toEqual([]);
		expect(java.ensureJava).not.toHaveBeenCalled();
		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'offline');
	});

	it('does not restart a server whose page was left, and leaves it crashed', async () => {
		const { unmount, spies, finishScan } = await crashDuringScan();
		unmount();
		await finishScan();

		expect(startCalls()).toEqual([]);
		expect(java.ensureJava).not.toHaveBeenCalled();
		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'crashed');
	});

	it('does not start the server twice when another start comes first', async () => {
		const { spies, finishScan } = await crashDuringScan();
		await act(async () => emitState('starting'));
		await finishScan();

		expect(startCalls()).toEqual([]);
		expect(java.ensureJava).not.toHaveBeenCalled();
		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'starting');
	});
});

describe('useServerRuntime — stopping a server that is still starting (BUG-085)', () => {
	const exitEvent = (state: string, stopRequested: boolean, exitCode: number | null) => ({
		directory: DIR,
		state,
		pid: null,
		startedAt: null,
		exitCode,
		stderrTail: [],
		stopRequested,
	});

	/** A start whose jar rejects `--nogui` but keeps running for a moment. */
	const startWithFlaggedError = async () => {
		mockInvoke('get_server_start_command', () => 'java -jar server.jar --nogui');
		mockInvoke('start_server', () => undefined);
		mockInvoke('stop_server', () => undefined);
		mockInvoke('force_kill_server', () => 'Server process was force killed.');
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));
		const view = renderRuntime(makeServer());
		await waitFor(() => expect(invokeMock).toHaveBeenCalled());
		await act(async () => {
			await view.result.current.handleStart();
		});
		await act(async () => {
			emitTauriEvent('server-output', { directory: DIR, stream: 'stderr', line: 'Unrecognized option: --nogui' });
		});
		invokeMock.mockClear();
		return view;
	};

	it.each(['handleStop', 'handleForceKill'] as const)('%s ends offline with no new start', async (action) => {
		const { result, spies } = await startWithFlaggedError();
		await act(async () => {
			await result.current[action]();
		});
		await act(async () => {
			emitTauriEvent('server-runtime-state', exitEvent('stopping', true, null));
			emitTauriEvent('server-runtime-state', exitEvent('offline', true, 0));
		});

		expect(invokeMock).not.toHaveBeenCalledWith('set_server_custom_flags', expect.anything());
		expect(invokeMock).not.toHaveBeenCalledWith('start_server', expect.anything());
		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'offline');
	});

	it('still recovers a boot that failed by itself with exit code 0', async () => {
		await startWithFlaggedError();
		await act(async () => {
			emitTauriEvent('server-runtime-state', exitEvent('offline', false, 0));
		});
		await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('start_server', expect.anything()));
	});
});

describe('useServerRuntime — a Force Kill that fails (BUG-102)', () => {
	it.each([
		['running-external', 'online'],
		['offline', 'offline'],
	])('shows what the backend reports: %s', async (state, status) => {
		mockInvoke('force_kill_server', () => Promise.reject('Access is denied.'));
		mockInvoke('get_server_runtime', () => ({ state, stderrTail: [], sample: null }));
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));
		const { result, spies } = renderRuntime(makeServer({ status: 'online' }));
		await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_server_runtime', expect.anything()));
		spies.setServerStatus.mockClear();

		await act(async () => {
			await result.current.handleForceKill();
		});

		expect(spies.setServerStatus.mock.calls).toEqual([
			['srv-1', 'closing'],
			['srv-1', status],
		]);
	});
});

describe('useServerRuntime — a Stop or Restart that is refused (BUG-128)', () => {
	const snapshot = (state: string) => ({ state, stderrTail: [], sample: null });

	/** The page of a running server, past its startup snapshot. */
	const renderOnline = async () => {
		mockInvoke('get_server_runtime', () => snapshot('running-external'));
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));
		const view = renderRuntime(makeServer({ status: 'online' }));
		await waitFor(() => expect(view.spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'online'));
		view.spies.setServerStatus.mockClear();
		view.spies.updateServerStats.mockClear();
		return view;
	};

	const refused = [
		['handleStop', 'stop_server'],
		['handleRestart', 'restart_server'],
	] as const;

	it.each(refused)('%s shows what the backend reports', async (action, command) => {
		mockInvoke(command, () => Promise.reject('Refused.'));
		const { result, spies } = await renderOnline();

		await act(async () => {
			await result.current[action]();
		});

		expect(spies.setServerStatus.mock.calls).toEqual([
			['srv-1', 'closing'],
			['srv-1', 'online'],
		]);
		expect(spies.updateServerStats).not.toHaveBeenCalled();
	});

	it.each(refused)('%s keeps the earlier status when the backend cannot say', async (action, command) => {
		mockInvoke(command, () => Promise.reject('Refused.'));
		const { result, spies } = await renderOnline();
		mockInvoke('get_server_runtime', () => Promise.reject('Runtime lock failed.'));

		await act(async () => {
			await result.current[action]();
		});

		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'online');
	});

	it('does not let a late answer overwrite a newer runtime event', async () => {
		mockInvoke('stop_server', () => Promise.reject('Refused.'));
		const { result, spies } = await renderOnline();
		let answer = (_: unknown) => {};
		mockInvoke('get_server_runtime', () => new Promise((resolve) => (answer = resolve)));
		invokeMock.mockClear();

		let stopping = Promise.resolve();
		act(() => {
			stopping = result.current.handleStop();
		});
		await waitFor(() => expect(invokeMock).toHaveBeenCalledWith('get_server_runtime', expect.anything()));
		await act(async () => {
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'offline',
				pid: null,
				startedAt: null,
				exitCode: 0,
				stderrTail: [],
				stopRequested: true,
			});
			answer(snapshot('running-external'));
			await stopping;
		});

		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'offline');
	});

	it('leaves the server online when a restart finds no Java', async () => {
		java.context = { runtimes: [], waitForRuntimes: async () => [] };
		java.ensureJava.mockResolvedValue(null);
		const { result, spies } = await renderOnline();

		await act(async () => {
			await result.current.handleRestart();
		});

		expect(invokeMock).not.toHaveBeenCalledWith('restart_server', expect.anything());
		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'online');
	});

	it('shows the backend status after a refused console stop', async () => {
		mockInvoke('send_server_command', () => Promise.reject('Refused.'));
		mockInvoke('get_server_runtime', () => snapshot('running-external'));
		mockInvoke('scan_server_contents', () => ({ plugins: [], worlds: [], datapacks: [], backups: [] }));
		const spies = { setServerStatus: vi.fn() };
		const server = makeServer({ status: 'online' });
		const { result } = renderHook(() =>
			useServerRuntime({
				server,
				serverId: server.id,
				isBusy: false,
				setIsBusy: vi.fn(),
				terminalInput: 'stop',
				setTerminalInput: vi.fn(),
				setErrorMessage: vi.fn(),
				updateServer: vi.fn(),
				updateServerStats: vi.fn(),
				appendTerminalLine: vi.fn(),
				...spies,
			}),
		);
		await waitFor(() => expect(spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'online'));
		spies.setServerStatus.mockClear();

		await act(async () => {
			await result.current.handleTerminalCommandSubmit({ preventDefault: () => {} } as React.FormEvent<HTMLFormElement>);
		});

		expect(spies.setServerStatus.mock.calls).toEqual([
			['srv-1', 'closing'],
			['srv-1', 'online'],
		]);
	});
});

describe('useServerRuntime — a refused Sleep or failed Start (BUG-139)', () => {
	const snapshot = (state: string) => ({ state, stderrTail: [], sample: null });

	const renderOnline = async () => {
		mockInvoke('get_server_runtime', () => snapshot('running-external'));
		mockInvoke('scan_server_contents', () => ({
			plugins: [],
			worlds: [],
			datapacks: [],
			backups: [],
		}));
		const view = renderRuntime(makeServer({ status: 'online' }));
		await waitFor(() => expect(view.spies.setServerStatus).toHaveBeenCalledWith('srv-1', 'online'));
		view.spies.setServerStatus.mockClear();
		return view;
	};

	it('shows a server that is not running as offline after Sleep', async () => {
		mockInvoke('sleep_server', () => Promise.reject('Server is not running.'));
		const { result, spies } = await renderOnline();
		mockInvoke('get_server_runtime', () => snapshot('offline'));

		await act(async () => {
			await result.current.handleSleep();
		});

		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'offline');
	});

	it.each([
		['handleStop', 'stop_server'],
		['handleSleep', 'sleep_server'],
	] as const)('%s does not guess over an event that arrived while failing', async (action, command) => {
		const { result, spies } = await renderOnline();
		mockInvoke(command, () => {
			emitTauriEvent('server-runtime-state', {
				directory: DIR,
				state: 'sleeping',
				pid: null,
				startedAt: null,
				exitCode: null,
				stderrTail: [],
			});
			return Promise.reject('Refused.');
		});
		mockInvoke('get_server_runtime', () => Promise.reject('Runtime lock failed.'));

		await act(async () => {
			await result.current[action]();
		});

		expect(spies.setServerStatus).toHaveBeenLastCalledWith('srv-1', 'sleeping');
	});
});
