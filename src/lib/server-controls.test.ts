import { afterEach, describe, expect, it, vi } from 'vitest';
import { createProvider } from '@/lib/server-provider';
import type { ServerStatus } from '@/data/servers';
import { emitTauriEvent, mockInvoke } from '@/test/tauri-mock';
import {
	forceKillServer,
	restartServer,
	sleepServer,
	startServer,
	stopServer,
	waitForServerStopped,
} from './server-controls';

afterEach(() => vi.useRealTimers());

describe('waitForServerStopped', () => {
	it('waits out a stop that takes minutes to save', async () => {
		vi.useFakeTimers();
		let state = 'stopping';
		mockInvoke('get_server_runtime', () => ({ state }));
		const stopped = waitForServerStopped({ directory: 'C:/servers/a' });

		await vi.advanceTimersByTimeAsync(5 * 60_000);
		state = 'offline';
		await vi.advanceTimersByTimeAsync(1000);

		await expect(stopped).resolves.toBe(true);
	});
});

describe('forceKillServer after a failed kill (BUG-102)', () => {
	const forceKill = async (state: string) => {
		mockInvoke('force_kill_server', () => Promise.reject('Access is denied.'));
		mockInvoke('get_server_runtime', () => ({ state }));
		const setServerStatus = vi.fn();
		const killed = await forceKillServer({
			server: { id: 'a', directory: 'C:/servers/a', provider: createProvider('paper'), status: 'online' },
			setServerStatus,
			updateServerStats: vi.fn(),
		});
		expect(killed).toBe(false);
		return setServerStatus.mock.calls.map(([, status]) => status);
	};

	it('shows a server that still runs as online', async () => {
		expect(await forceKill('running-external')).toEqual(['closing', 'online']);
	});

	it('shows a server that is gone as offline', async () => {
		expect(await forceKill('offline')).toEqual(['closing', 'offline']);
	});
});

const setup = (status: ServerStatus) => ({
	server: {
		id: 'a',
		directory: 'C:/servers/a',
		provider: createProvider('paper'),
		status,
	},
	setServerStatus: vi.fn(),
	updateServerStats: vi.fn(),
});

const shown = (context: ReturnType<typeof setup>) =>
	context.setServerStatus.mock.calls.map(([, status]) => status);

const runtimeEvent = (state: string) =>
	emitTauriEvent('server-runtime-state', { directory: 'C:/servers/a', state });

describe('a refused card action (BUG-139)', () => {
	it('shows a sleeping server whose start failed as sleeping, without starting stats', async () => {
		mockInvoke('start_server', () => Promise.reject('Java was not found.'));
		mockInvoke('get_server_runtime', () => ({ state: 'sleeping' }));
		const context = setup('sleeping');

		await expect(startServer(context)).resolves.toBe(false);

		expect(shown(context)).toEqual(['starting', 'sleeping']);
		expect(context.updateServerStats).toHaveBeenLastCalledWith(
			'a',
			expect.not.objectContaining({ uptime: expect.anything() }),
		);
	});

	it('shows a server that is not running as offline after a refused Sleep', async () => {
		mockInvoke('sleep_server', () => Promise.reject('Server is not running.'));
		mockInvoke('get_server_runtime', () => ({ state: 'offline' }));
		const context = setup('online');

		await expect(sleepServer(context)).resolves.toBe(false);

		expect(shown(context)).toEqual(['closing', 'offline']);
	});

	it.each([
		['start_server', startServer, 'sleeping', 'starting'],
		['sleep_server', sleepServer, 'online', 'closing'],
		['stop_server', stopServer, 'sleeping', 'closing'],
		['restart_server', restartServer, 'online', 'closing'],
		['force_kill_server', forceKillServer, 'online', 'closing'],
	] as const)(
		'keeps the earlier status when the backend cannot say: %s',
		async (command, action, status, during) => {
			mockInvoke(command, () => Promise.reject('Refused.'));
			mockInvoke('get_server_runtime', () => Promise.reject('Runtime lock failed.'));
			const context = setup(status);

			await action(context);

			expect(shown(context)).toEqual([during, status]);
		},
	);

	it('does not let a late answer overwrite a newer runtime event', async () => {
		mockInvoke('stop_server', () => Promise.reject('Refused.'));
		mockInvoke('get_server_runtime', () => {
			runtimeEvent('offline');
			return { state: 'online' };
		});
		const context = setup('online');

		await stopServer(context);

		expect(shown(context)).toEqual(['closing']);
	});

	it('does not guess over an event that arrived while the command was failing', async () => {
		mockInvoke('stop_server', () => {
			runtimeEvent('offline');
			return Promise.reject('Refused.');
		});
		mockInvoke('get_server_runtime', () => Promise.reject('Runtime lock failed.'));
		const context = setup('online');

		await stopServer(context);

		expect(shown(context)).toEqual(['closing']);
	});
});
