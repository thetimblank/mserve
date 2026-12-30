import { afterEach, describe, expect, it, vi } from 'vitest';
import { createProvider } from '@/lib/server-provider';
import { mockInvoke } from '@/test/tauri-mock';
import { forceKillServer, waitForServerStopped } from './server-controls';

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
			server: { id: 'a', directory: 'C:/servers/a', provider: createProvider('paper') },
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
