import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { mockInvoke, invokeMock } from '@/test/tauri-mock';
import ImportServer from './import-server';

const store = vi.hoisted(() => ({
	servers: [{ id: 'srv-1', name: 'Survival', directory: '/old/Survival' }],
	addServer: vi.fn(),
	updateServer: vi.fn(),
}));
vi.mock('@/data/servers', () => ({ useServers: () => store }));
vi.mock('@/lib/mserve-sync', () => ({
	syncMserveJsonWithRepair: async () => ({
		config: { id: importedId(), file: 'paper.jar', provider: { name: 'paper' } },
		updated: false,
		repaired: false,
	}),
}));

let id = 'srv-1';
const importedId = () => id;

const importFolder = async (directory: string) => {
	render(
		<MemoryRouter>
			<ImportServer />
		</MemoryRouter>,
	);
	fireEvent.click(screen.getByRole('button', { name: /import server/i }));
	fireEvent.change(screen.getByLabelText('Server Location'), { target: { value: directory } });
	fireEvent.click(screen.getByRole('button', { name: /^import server$/i }));
	await waitFor(() =>
		expect(store.addServer.mock.calls.length + store.updateServer.mock.calls.length).toBe(1),
	);
};

describe('ImportServer', () => {
	beforeEach(() => {
		store.addServer.mockClear();
		store.updateServer.mockClear();
		mockInvoke('import_server', (args) => ({ ok: true, id, directory: args?.directory }));
	});

	// BUG-081: the backend needs the listed servers to tell a copy from a move.
	it('sends the listed servers and adds a server with a new id', async () => {
		id = 'srv-2';
		await importFolder('/new/Survival - Copy');
		expect(invokeMock).toHaveBeenCalledWith('import_server', {
			directory: '/new/Survival - Copy',
			listed: [{ id: 'srv-1', directory: '/old/Survival' }],
		});
		expect(store.addServer).toHaveBeenCalledWith(expect.objectContaining({ id: 'srv-2' }));
	});

	// BUG-081: adding it was silently dropped, so the listed folder never changed.
	it('points a listed server at its new folder after a move', async () => {
		id = 'srv-1';
		await importFolder('/new/Survival');
		expect(store.updateServer).toHaveBeenCalledWith(
			'srv-1',
			expect.objectContaining({ directory: '/new/Survival' }),
		);
		expect(store.addServer).not.toHaveBeenCalled();
	});
});
