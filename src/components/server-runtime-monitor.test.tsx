import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, screen, waitFor } from '@testing-library/react';
import { emitTauriEvent, invokeMock, listenMock, mockInvoke } from '@/test/tauri-mock';
import { createProvider } from '@/lib/server-provider';
import { stopServer } from '@/lib/server-controls';
import { claimServerRuntime, releaseServerRuntime } from '@/lib/server-runtime-registry';
import { ServersProvider, useServers, type Server } from '@/data/servers';
import { UserProvider } from '@/data/user';
import { JavaRuntimesProvider } from '@/data/java-runtimes';
import { JavaDownloadProvider } from '@/data/java-download';
import { MemoryRouter } from 'react-router-dom';
import { toast } from 'sonner';
import { getJoinPrompts, resetJoinPrompts } from '@/lib/join-prompt-store';
import { ServerRuntimeMonitor } from './server-runtime-monitor';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const STORAGE_KEY = 'mserve.servers.v4';

const storedServer = (id: string): Partial<Server> => ({
	id,
	name: id,
	directory: `C:/servers/${id}`,
	file: 'server.jar',
	ram: 2,
	storage_limit: 200,
	auto_backup: [],
	auto_backup_interval: 120,
	auto_restart: false,
	custom_flags: [],
	provider: createProvider('paper', { file: 'server.jar' }),
	telemetry_host: '127.0.0.1',
	telemetry_port: 25565,
	created_at: '2026-01-01T00:00:00.000Z',
});

const wrapper = ({ children }: { children: React.ReactNode }) => (
	<MemoryRouter>
		<UserProvider>
			<JavaRuntimesProvider>
				<ServersProvider>
					<JavaDownloadProvider>
						<ServerRuntimeMonitor />
						{children}
					</JavaDownloadProvider>
				</ServersProvider>
			</JavaRuntimesProvider>
		</UserProvider>
	</MemoryRouter>
);

afterEach(() => {
	window.localStorage.clear();
});

describe('ServerRuntimeMonitor startup snapshot', () => {
	it('adopts every already-running server, not just the first snapshot to resolve', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a'), storedServer('b')]));
		mockInvoke('detect_java_runtimes', () => ({ runtimes: [], errors: [], scannedCandidates: 0 }));
		// Real IPC resolves on a later task, so React re-renders between servers.
		mockInvoke('get_server_runtime', async (args) => {
			const delay = String(args?.directory).endsWith('a') ? 5 : 20;
			await new Promise((resolve) => setTimeout(resolve, delay));
			return {
				state: 'online',
				pid: 1,
				startedAt: null,
				exitCode: null,
				stderrTail: [],
				sample: null,
				serverPort: null,
			};
		});

		const { result } = renderHook(() => useServers(), { wrapper });

		await waitFor(() => {
			expect(result.current.servers.map((server) => server.status)).toEqual(['online', 'online']);
		});
	});

	it('lets a lifecycle event that arrives first win over a slower snapshot', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a')]));
		mockInvoke('detect_java_runtimes', () => ({ runtimes: [], errors: [], scannedCandidates: 0 }));
		let resolveSnapshot!: () => void;
		mockInvoke(
			'get_server_runtime',
			() =>
				new Promise((resolve) => {
					resolveSnapshot = () =>
						resolve({
							state: 'offline',
							pid: null,
							startedAt: null,
							exitCode: null,
							stderrTail: [],
							sample: null,
							serverPort: null,
						});
				}),
		);

		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(resolveSnapshot).toBeTypeOf('function'));
		await waitFor(() => expect(listenMock).toHaveBeenCalledWith('server-runtime-state', expect.any(Function)));

		act(() => {
			emitTauriEvent('server-runtime-state', {
				directory: 'C:/servers/a',
				state: 'starting',
				pid: 1,
				startedAt: null,
				exitCode: null,
				stderrTail: [],
				serverPort: null,
			});
		});
		await act(async () => {
			resolveSnapshot();
		});

		expect(result.current.servers[0].status).toBe('starting');
	});
});

describe('ServerRuntimeMonitor automatic backups', () => {
	it('rescans a server after the backend reports a new automatic backup', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a')]));
		mockInvoke('detect_java_runtimes', () => ({ runtimes: [], errors: [], scannedCandidates: 0 }));
		mockInvoke('get_server_runtime', () => ({ state: 'offline', stderrTail: [], sample: null }));
		mockInvoke('scan_server_contents', () => ({
			plugins: [],
			mods: [],
			worlds: [],
			datapacks: [],
			backups: [{ directory: 'C:/servers/a/.backups/b1', createdAt: '2026-10-28T00:00:00Z', reason: 'on_close' }],
			worldsSizeBytes: 0,
			backupsSizeBytes: 10,
		}));

		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.isReady).toBe(true));
		await waitFor(() =>
			expect(listenMock).toHaveBeenCalledWith('server-backups-changed', expect.any(Function)),
		);

		await act(async () => {
			emitTauriEvent('server-backups-changed', {
				directory: 'C:/servers/a',
				reason: 'on_close',
				deletedBackupsCount: 0,
				error: null,
			});
		});

		await waitFor(() => expect(result.current.servers[0].backups).toHaveLength(1));
	});

	it('shows one storage limit toast per server, under the id manual backups use (BUG-058)', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a'), storedServer('b')]));
		mockInvoke('detect_java_runtimes', () => ({ runtimes: [], errors: [], scannedCandidates: 0 }));
		mockInvoke('get_server_runtime', () => ({ state: 'offline', stderrTail: [], sample: null }));
		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.isReady).toBe(true));
		await waitFor(() =>
			expect(listenMock).toHaveBeenCalledWith('server-backups-changed', expect.any(Function)),
		);
		vi.mocked(toast.error).mockClear();

		const error = 'Backup storage limit exceeded: too big.';
		act(() => {
			for (const id of ['a', 'b']) {
				emitTauriEvent('server-backups-changed', {
					directory: `C:/servers/${id}`,
					reason: 'interval',
					deletedBackupsCount: 0,
					error,
				});
			}
		});

		expect(vi.mocked(toast.error).mock.calls).toEqual([
			[`a: auto backup failed. ${error}`, { duration: Infinity, id: 'backup-storage-limit-a' }],
			[`b: auto backup failed. ${error}`, { duration: Infinity, id: 'backup-storage-limit-b' }],
		]);
	});
});


describe('ServerRuntimeMonitor boot crash during the startup Java scan', () => {
	const runtime = (majorVersion: number) => ({
		executablePath: `C:/jdk${majorVersion}/bin/java.exe`,
		majorVersion,
		version: `${majorVersion}`,
		source: 'path',
	});

	const crashDuringScan = async () => {
		const provider = createProvider('paper', { file: 'server.jar', minecraft_version: '1.21' });
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([{ ...storedServer('a'), provider }]));
		let finishScan!: () => void;
		mockInvoke(
			'detect_java_runtimes',
			() =>
				new Promise((resolve) => {
					finishScan = () => resolve({ runtimes: [runtime(21), runtime(25)], errors: [], scannedCandidates: 2 });
				}),
		);
		mockInvoke('get_server_runtime', () => ({ state: 'offline', stderrTail: [], sample: null }));

		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.isReady).toBe(true));
		await waitFor(() => expect(listenMock).toHaveBeenCalledWith('server-runtime-state', expect.any(Function)));
		await act(async () => {
			const state = { directory: 'C:/servers/a', pid: null, startedAt: null, stderrTail: [], serverPort: null };
			emitTauriEvent('server-runtime-state', { ...state, state: 'starting', exitCode: null });
			emitTauriEvent('server-output', {
				directory: 'C:/servers/a',
				stream: 'stderr',
				line: 'java.lang.UnsupportedClassVersionError: class file version 69.0',
			});
			emitTauriEvent('server-runtime-state', { ...state, state: 'crashed', exitCode: 1 });
		});
		return { result, finishScan: () => act(async () => finishScan()) };
	};

	const startCalls = () => invokeMock.mock.calls.filter(([command]) => command === 'start_server');

	it('waits for the scan and retries on an installed Java', async () => {
		const { result, finishScan } = await crashDuringScan();
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(result.current.servers[0].status).toBe('starting');

		await finishScan();

		await waitFor(() => expect(startCalls()).toHaveLength(1));
		expect(startCalls()[0][1]).toEqual({ directory: 'C:/servers/a', javaExecutable: 'C:/jdk25/bin/java.exe' });
		expect(screen.queryByRole('dialog')).toBeNull();
	});

	it('drops the retry when the user stops the server meanwhile', async () => {
		const { result, finishScan } = await crashDuringScan();
		await act(async () => {
			const { servers, setServerStatus, updateServerStats } = result.current;
			expect(await stopServer({ server: servers[0], setServerStatus, updateServerStats })).toBe(true);
		});
		await finishScan();

		expect(startCalls()).toEqual([]);
		expect(screen.queryByRole('dialog')).toBeNull();
		expect(result.current.servers[0].status).toBe('offline');
	});
});

describe('ServerRuntimeMonitor boot failures of a server with no page open (BUG-085)', () => {
	const state = { directory: 'C:/servers/a', pid: null, startedAt: null, stderrTail: [], serverPort: null };

	const startWithFlaggedError = async () => {
		const provider = createProvider('paper', { file: 'server.jar', minecraft_version: '1.21' });
		window.localStorage.setItem(
			STORAGE_KEY,
			JSON.stringify([{ ...storedServer('a'), provider, custom_flags: ['--nogui'] }]),
		);
		mockInvoke('detect_java_runtimes', () => ({
			runtimes: [{ executablePath: 'C:/jdk21/bin/java.exe', majorVersion: 21, version: '21', source: 'path' }],
			errors: [],
			scannedCandidates: 1,
		}));
		mockInvoke('get_server_runtime', () => ({ state: 'offline', stderrTail: [], sample: null }));
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('start_server', () => undefined);

		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.isReady).toBe(true));
		await waitFor(() => expect(listenMock).toHaveBeenCalledWith('server-runtime-state', expect.any(Function)));
		await act(async () => {
			emitTauriEvent('server-runtime-state', { ...state, state: 'starting', exitCode: null });
			emitTauriEvent('server-output', {
				directory: 'C:/servers/a',
				stream: 'stderr',
				line: 'Unrecognized option: --nogui',
			});
		});
		return { result };
	};

	const startCalls = () => invokeMock.mock.calls.filter(([command]) => command === 'start_server');

	it('ends a requested stop offline with no new start', async () => {
		const { result } = await startWithFlaggedError();
		await act(async () => {
			emitTauriEvent('server-runtime-state', { ...state, state: 'stopping', exitCode: null, stopRequested: true });
			emitTauriEvent('server-runtime-state', { ...state, state: 'offline', exitCode: 0, stopRequested: true });
		});

		expect(startCalls()).toEqual([]);
		expect(result.current.servers[0].status).toBe('offline');
	});

	it('still recovers a boot that failed by itself with exit code 0', async () => {
		await startWithFlaggedError();
		await act(async () => {
			emitTauriEvent('server-runtime-state', { ...state, state: 'offline', exitCode: 0, stopRequested: false });
		});
		await waitFor(() => expect(startCalls()).toHaveLength(1));
	});
});

describe('ServerRuntimeMonitor after a server page had the server (BUG-086)', () => {
	const send = (state: string, exitCode: number | null = null) =>
		emitTauriEvent('server-runtime-state', {
			directory: 'C:/servers/a',
			state,
			pid: null,
			startedAt: null,
			exitCode,
			stderrTail: [],
			serverPort: null,
			stopRequested: false,
		});
	const flagError = () =>
		emitTauriEvent('server-output', {
			directory: 'C:/servers/a',
			stream: 'stderr',
			line: 'Unrecognized option: --nogui',
		});

	const mountRunningServer = async () => {
		window.localStorage.setItem(
			STORAGE_KEY,
			JSON.stringify([{ ...storedServer('a'), custom_flags: ['--nogui'] }]),
		);
		mockInvoke('detect_java_runtimes', () => ({
			runtimes: [{ executablePath: 'C:/jdk21/bin/java.exe', majorVersion: 21, version: '21', source: 'path' }],
			errors: [],
			scannedCandidates: 1,
		}));
		mockInvoke('get_server_runtime', () => ({ state: 'online', stderrTail: [], sample: null }));
		mockInvoke('set_server_custom_flags', () => undefined);
		mockInvoke('start_server', () => undefined);
		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.servers[0]?.status).toBe('online'));
		await waitFor(() => expect(listenMock).toHaveBeenCalledWith('server-runtime-state', expect.any(Function)));
	};

	const startCalls = () => invokeMock.mock.calls.filter(([command]) => command === 'start_server');

	afterEach(() => releaseServerRuntime('a'));

	it('recovers a boot crash after a stop that happened on the page', async () => {
		await mountRunningServer();
		await act(async () => {
			claimServerRuntime('a');
			send('stopping');
			send('offline', 0);
			releaseServerRuntime('a');

			send('starting');
			flagError();
			send('crashed', 1);
		});
		await waitFor(() => expect(startCalls()).toHaveLength(1));
	});

	it('leaves a crash alone when the server came online on the page', async () => {
		await mountRunningServer();
		await act(async () => {
			claimServerRuntime('a');
			send('offline', 0);
			send('starting');
			send('online');
			releaseServerRuntime('a');

			flagError();
			send('crashed', 1);
		});
		expect(startCalls()).toEqual([]);
	});
});

describe('ServerRuntimeMonitor whitelist join prompts', () => {
	const NOT_WHITELISTED =
		'[12:00:01 INFO]: Disconnecting Steve (/10.0.0.2:51234): You are not whitelisted on this server!';
	const state = { pid: 1, startedAt: null, exitCode: null, stderrTail: [], serverPort: null };

	const mountWith = async (servers: Partial<Server>[]) => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify(servers));
		mockInvoke('detect_java_runtimes', () => ({ runtimes: [], errors: [], scannedCandidates: 0 }));
		mockInvoke('get_server_runtime', () => ({ state: 'online', stderrTail: [], sample: null }));
		const { result } = renderHook(() => useServers(), { wrapper });
		await waitFor(() => expect(result.current.isReady).toBe(true));
		await waitFor(() => expect(listenMock).toHaveBeenCalledWith('server-output', expect.any(Function)));
	};

	afterEach(() => {
		resetJoinPrompts();
	});

	it('turns a live not-whitelisted line into a prompt, and clears it when the server stops', async () => {
		await mountWith([storedServer('a')]);

		act(() => {
			emitTauriEvent('server-output', { directory: 'C:/servers/a', stream: 'stdout', line: NOT_WHITELISTED });
		});
		expect(getJoinPrompts('C:/servers/a').map((prompt) => prompt.player)).toEqual(['Steve']);

		act(() => {
			emitTauriEvent('server-runtime-state', { ...state, directory: 'C:/servers/a', state: 'online' });
		});
		expect(getJoinPrompts('C:/servers/a')).toHaveLength(1);

		act(() => {
			emitTauriEvent('server-runtime-state', { ...state, directory: 'C:/servers/a', state: 'stopping' });
		});
		expect(getJoinPrompts('C:/servers/a')).toEqual([]);
	});

	it('records nothing for a server whose prompt is off', async () => {
		await mountWith([{ ...storedServer('a'), whitelist_join_prompt: 'off' }]);

		act(() => {
			emitTauriEvent('server-output', { directory: 'C:/servers/a', stream: 'stdout', line: NOT_WHITELISTED });
		});
		expect(getJoinPrompts('C:/servers/a')).toEqual([]);
	});
});
