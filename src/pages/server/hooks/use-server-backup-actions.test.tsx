import { act, renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { mockInvoke } from '@/test/tauri-mock';

const { toastMock } = vi.hoisted(() => ({
	toastMock: {
		error: vi.fn(),
		success: vi.fn(),
		warning: vi.fn(),
		loading: vi.fn(() => 'loading-toast'),
		dismiss: vi.fn(),
	},
}));

vi.mock('sonner', () => ({ toast: toastMock }));

import { useServerBackupActions } from './use-server-backup-actions';

const STORAGE_LIMIT_ERROR =
	'Backup storage limit exceeded: the server contents are larger than the configured storage limit.';

const makeServer = (id: string): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), { id, file: 'server.jar', directory: `C:/servers/${id}` }),
	name: `Server ${id}`,
});

const renderActions = (id = 'srv') =>
	renderHook(() =>
		useServerBackupActions({
			server: makeServer(id),
			serverId: id,
			isBusy: false,
			setIsBusy: vi.fn(),
			updateServer: vi.fn(),
			syncServerContents: vi.fn(async () => {}),
			showError: vi.fn((_err: unknown, fallback: string) => fallback),
		}),
	);

describe('useServerBackupActions', () => {
	beforeEach(() => {
		for (const spy of Object.values(toastMock)) spy.mockClear();
	});

	const restoreRefusedWith = async (backendError: string) => {
		mockInvoke('restore_server_backup', () => {
			throw backendError;
		});
		const { result } = renderActions();

		await act(() => result.current.handleRestoreBackup('C:/servers/srv/.backups/a'));

		expect(toastMock.dismiss).toHaveBeenCalledWith('loading-toast');
		expect(toastMock.error).toHaveBeenCalledTimes(1);
		const [title, options] = toastMock.error.mock.calls[0] as unknown as [
			string,
			{ description?: string; id?: string },
		];
		expect(title).toBe('Server srv: restore stopped. Nothing was changed.');
		expect(`${title} ${options.description}`).not.toContain('\u2014');
		// Not the backup toasts' id: sonner would carry this description over.
		expect(options.id).toBe('restore-storage-limit-srv');
		return options.description;
	};

	it('explains that a restore refused by the storage limit changed nothing', async () => {
		expect(await restoreRefusedWith(STORAGE_LIMIT_ERROR)).toBe(
			'Before restoring, mserve backs up the current server, and that backup does not fit the storage limit. Raise the limit in Backups > Settings > Storage limit.',
		);
	});

	it('suggests unlocking backups when locked ones fill the storage limit on restore', async () => {
		expect(
			await restoreRefusedWith(
				'Backup storage limit exceeded: locked backups occupy the storage budget. Unlock or delete some, or raise the limit.',
			),
		).toBe(
			'Before restoring, mserve backs up the current server, and that backup does not fit the storage limit. Raise the limit in Backups > Settings > Storage limit, or unlock or delete locked backups.',
		);
	});

	const restoreReturning = async (skippedWorlds: { names: string[]; folder: string } | null) => {
		mockInvoke('restore_server_backup', () => ({
			deletedBackupsCount: 0,
			snapshotCreated: true,
			skippedWorlds,
		}));
		const { result } = renderActions();
		await act(() => result.current.handleRestoreBackup('C:/servers/srv/.backups/a'));
	};

	it('says a restore that left worlds out was only partial, and where they are', async () => {
		await restoreReturning({
			names: ['lobby', 'skyblock'],
			folder: 'C:/servers/srv/.backups/a/mserve-world-container',
		});

		expect(toastMock.success).not.toHaveBeenCalled();
		expect(toastMock.warning).toHaveBeenCalledWith('a was only partly restored', {
			id: 'loading-toast',
			description:
				"Not restored: lobby, skyblock. The world folder is outside the server folder, where other servers may keep worlds, so only this server's own were replaced. To restore the others, copy them by hand from C:/servers/srv/.backups/a/mserve-world-container",
			duration: Infinity,
		});
	});

	it('reports a full restore as one', async () => {
		await restoreReturning(null);

		expect(toastMock.warning).not.toHaveBeenCalled();
		expect(toastMock.success).toHaveBeenCalledWith('Backup created and a has been restored', {
			id: 'loading-toast',
		});
	});

	it('keeps the storage limit message for a manual backup', async () => {
		mockInvoke('create_server_backup', () => {
			throw STORAGE_LIMIT_ERROR;
		});
		const { result } = renderActions();

		await act(() => result.current.handleCreateBackup());

		expect(toastMock.error).toHaveBeenCalledWith(`Server srv: backup failed. ${STORAGE_LIMIT_ERROR}`, {
			duration: Infinity,
			id: 'backup-storage-limit-srv',
		});
	});

	it('keeps the storage limit toasts of two servers apart (BUG-058)', async () => {
		const refuse = () => {
			throw STORAGE_LIMIT_ERROR;
		};
		mockInvoke('create_server_backup', refuse);
		mockInvoke('restore_server_backup', refuse);

		for (const id of ['a', 'b']) {
			const { result } = renderActions(id);
			await act(() => result.current.handleCreateBackup());
			await act(() => result.current.handleRestoreBackup(`C:/servers/${id}/.backups/one`));
		}

		const calls = toastMock.error.mock.calls as unknown as [string, { id: string }][];
		expect(calls.map(([title, { id }]) => [title.split(':')[0], id])).toEqual([
			['Server a', 'backup-storage-limit-a'],
			['Server a', 'restore-storage-limit-a'],
			['Server b', 'backup-storage-limit-b'],
			['Server b', 'restore-storage-limit-b'],
		]);
	});
});
