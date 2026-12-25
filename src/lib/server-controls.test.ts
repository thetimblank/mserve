import { afterEach, describe, expect, it, vi } from 'vitest';
import { mockInvoke } from '@/test/tauri-mock';
import { waitForServerStopped } from './server-controls';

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
