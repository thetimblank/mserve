import { beforeEach, describe, expect, it, vi } from 'vitest';

const mocks = vi.hoisted(() => ({
	isTauri: vi.fn(() => true),
	check: vi.fn(),
	invoke: vi.fn(),
	/** The order of the download, the backend commands and the install. */
	steps: [] as string[],
}));

vi.mock('@tauri-apps/api/core', () => ({ isTauri: mocks.isTauri, invoke: mocks.invoke }));
vi.mock('@tauri-apps/plugin-updater', () => ({ check: mocks.check }));

import {
	checkForAppUpdate,
	getAppUpdaterSnapshot,
	installAppUpdate,
	resetAppUpdaterForTests,
} from './app-updater';
import { describeAppUpdate } from '@/pages/settings/hooks/use-app-update';

type FakeEvent =
	| { event: 'Started'; data: { contentLength?: number } }
	| { event: 'Progress'; data: { chunkLength: number } }
	| { event: 'Finished' };

const fakeUpdate = (version: string, download?: (onEvent: (event: FakeEvent) => void) => Promise<void>) => ({
	version,
	download: vi.fn(async (onEvent: (event: FakeEvent) => void) => {
		mocks.steps.push('download');
		if (download) await download(onEvent);
	}),
	install: vi.fn(async () => {
		mocks.steps.push('install');
	}),
});

beforeEach(() => {
	resetAppUpdaterForTests();
	mocks.isTauri.mockReturnValue(true);
	mocks.check.mockReset();
	mocks.steps.length = 0;
	mocks.invoke.mockReset();
	mocks.invoke.mockImplementation(async (command: string) => {
		mocks.steps.push(command);
		return command === 'resume_after_failed_update' ? true : undefined;
	});
});

describe('checkForAppUpdate', () => {
	it('stores the update it finds', async () => {
		mocks.check.mockResolvedValue(fakeUpdate('3.8.0'));
		const update = await checkForAppUpdate();
		expect(update?.version).toBe('3.8.0');
		expect(getAppUpdaterSnapshot().available?.version).toBe('3.8.0');
		expect(getAppUpdaterSnapshot().lastCheckedAt).not.toBeNull();
	});

	it('shares one request between concurrent checks', async () => {
		mocks.check.mockResolvedValue(null);
		await Promise.all([checkForAppUpdate(), checkForAppUpdate(), checkForAppUpdate()]);
		expect(mocks.check).toHaveBeenCalledTimes(1);
	});

	it('stores a failure instead of rejecting', async () => {
		mocks.check.mockRejectedValue(new Error('offline'));
		await expect(checkForAppUpdate()).resolves.toBeNull();
		expect(getAppUpdaterSnapshot().error).toBe('offline');
		expect(getAppUpdaterSnapshot().status).toBe('idle');
	});

	it('does nothing outside the desktop app', async () => {
		mocks.isTauri.mockReturnValue(false);
		await expect(checkForAppUpdate()).resolves.toBeNull();
		expect(mocks.check).not.toHaveBeenCalled();
	});
});

describe('installAppUpdate', () => {
	it('reports progress and ends installed', async () => {
		const seen: Array<number | null> = [];
		mocks.check.mockResolvedValue(
			fakeUpdate('3.8.0', async (onEvent) => {
				onEvent({ event: 'Started', data: { contentLength: 200 } });
				onEvent({ event: 'Progress', data: { chunkLength: 50 } });
				seen.push(getAppUpdaterSnapshot().progress);
				onEvent({ event: 'Progress', data: { chunkLength: 150 } });
				seen.push(getAppUpdaterSnapshot().progress);
				onEvent({ event: 'Finished' });
			}),
		);
		await checkForAppUpdate();
		await expect(installAppUpdate()).resolves.toBe(true);
		expect(seen).toEqual([0.25, 1]);
		expect(getAppUpdaterSnapshot().status).toBe('installed');
	});

	it('keeps the update available when the install fails', async () => {
		mocks.check.mockResolvedValue(
			fakeUpdate('3.8.0', async () => {
				throw new Error('signature mismatch');
			}),
		);
		await checkForAppUpdate();
		await expect(installAppUpdate()).resolves.toBe(false);
		expect(getAppUpdaterSnapshot().error).toBe('signature mismatch');
		expect(getAppUpdaterSnapshot().available?.version).toBe('3.8.0');
	});

	it('stops the servers between the download and the install', async () => {
		mocks.check.mockResolvedValue(fakeUpdate('3.8.0'));
		await checkForAppUpdate();
		await installAppUpdate();
		expect(mocks.steps).toEqual(['download', 'stop_servers_for_update', 'install']);
	});

	it('stops no server when the download fails', async () => {
		const update = fakeUpdate('3.8.0', async () => {
			throw new Error('offline');
		});
		mocks.check.mockResolvedValue(update);
		await checkForAppUpdate();
		await expect(installAppUpdate()).resolves.toBe(false);
		expect(mocks.steps).toEqual(['download']);
	});

	it('lets servers be started again when the install fails', async () => {
		const update = fakeUpdate('3.8.0');
		update.install.mockRejectedValue(new Error('no space left'));
		mocks.check.mockResolvedValue(update);
		await checkForAppUpdate();
		await expect(installAppUpdate()).resolves.toBe(false);
		expect(mocks.steps).toEqual(['download', 'stop_servers_for_update', 'resume_after_failed_update']);
		expect(getAppUpdaterSnapshot().error).toBe('no space left Servers that were running are stopped now.');
		expect(getAppUpdaterSnapshot().status).toBe('idle');
	});

	it('does not check again once an update is installed', async () => {
		mocks.check.mockResolvedValue(fakeUpdate('3.8.0'));
		await checkForAppUpdate();
		await installAppUpdate();
		await checkForAppUpdate();
		expect(mocks.check).toHaveBeenCalledTimes(1);
	});
});

describe('describeAppUpdate', () => {
	it('walks through the states', async () => {
		expect(describeAppUpdate(false, getAppUpdaterSnapshot())).toMatch(/desktop app builds only/);
		expect(describeAppUpdate(true, getAppUpdaterSnapshot())).toBe('Not checked yet.');

		mocks.check.mockResolvedValue(null);
		await checkForAppUpdate();
		expect(describeAppUpdate(true, getAppUpdaterSnapshot())).toBe('You are on the latest version.');

		mocks.check.mockResolvedValue(fakeUpdate('3.8.0'));
		await checkForAppUpdate();
		expect(describeAppUpdate(true, getAppUpdaterSnapshot())).toBe('Update 3.8.0 is available.');
	});
});
