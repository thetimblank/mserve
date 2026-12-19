import React from 'react';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { mockInvoke } from '@/test/tauri-mock';

import { BackupSettingsDrawer } from './backup-settings-drawer';
import type { BackupSettingsUpdate } from './hooks/use-server-backup-actions';

vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ servers: [] }),
}));

const makeServer = (): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), {
		id: 'srv',
		file: 'server.jar',
		directory: 'C:/servers/Survival',
	}),
	auto_backup: [],
	backup_max_count: 0,
});

/** The sheet with a server whose settings update the way the Backups tab updates them. */
const Harness: React.FC<{ onSave: (settings: BackupSettingsUpdate) => Promise<void> }> = ({ onSave }) => {
	const [server, setServer] = React.useState(makeServer);
	const [open, setOpen] = React.useState(true);
	return (
		<>
			<BackupSettingsDrawer
				server={server}
				open={open}
				onOpenChange={setOpen}
				onSave={async (settings) => {
					await onSave(settings);
					setServer((current) => ({ ...current, ...settings }));
				}}
			/>
			<span data-testid='open'>{String(open)}</span>
		</>
	);
};

describe('BackupSettingsDrawer', () => {
	beforeEach(() => {
		// Radix's slider (the storage limit) measures with ResizeObserver, which jsdom lacks.
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				unobserve() {}
				disconnect() {}
			},
		);
		mockInvoke('get_disk_space', () => ({ totalBytes: 500e9, availableBytes: 200e9, mountPoint: 'C:\\' }));
		mockInvoke('scan_server_backups', () => []);
	});

	it('saves a trigger the moment it is ticked, with no Save button', async () => {
		const onSave = vi.fn(async () => {});
		render(<Harness onSave={onSave} />);

		await act(async () => fireEvent.click(screen.getByRole('checkbox', { name: /When the server stops/ })));

		expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ auto_backup: ['on_close'] }));
		expect(screen.queryByRole('button', { name: /Save settings/ })).not.toBeInTheDocument();
	});

	it('saves a typed limit only when its field loses focus, so retention never sees a half-typed one', async () => {
		const onSave = vi.fn(async () => {});
		render(<Harness onSave={onSave} />);
		const maxBackups = screen.getByLabelText('Max backups');

		act(() => maxBackups.focus());
		fireEvent.change(maxBackups, { target: { value: '1' } });
		await act(() => new Promise((resolve) => setTimeout(resolve, 1000)));
		expect(onSave).not.toHaveBeenCalled();

		fireEvent.change(maxBackups, { target: { value: '10' } });
		await act(async () => maxBackups.blur());
		expect(onSave.mock.calls).toEqual([[expect.objectContaining({ backup_max_count: 10 })]]);
	});

	it('keeps the last edit when the sheet closes while a save runs', async () => {
		let finishFirst: () => void = () => {};
		const onSave = vi.fn(
			(settings: BackupSettingsUpdate) =>
				new Promise<void>((resolve) => {
					if (settings.backup_max_count === 0) finishFirst = resolve;
					else resolve();
				}),
		);
		render(<Harness onSave={onSave} />);

		await act(async () => fireEvent.click(screen.getByRole('checkbox', { name: /When the server stops/ })));
		const maxBackups = screen.getByLabelText('Max backups');
		act(() => maxBackups.focus());
		fireEvent.change(maxBackups, { target: { value: '5' } });
		await act(async () => fireEvent.click(screen.getByRole('button', { name: 'Done' })));
		expect(screen.getByTestId('open')).toHaveTextContent('false');

		await act(async () => finishFirst());

		expect(onSave).toHaveBeenLastCalledWith(
			expect.objectContaining({ auto_backup: ['on_close'], backup_max_count: 5 }),
		);
	});
});
