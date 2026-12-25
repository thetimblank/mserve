/** Settings > Danger zone: what removing and deleting say, and what they tell the servers list. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';

import type { Server } from '@/data/servers';
import { normalizeServer } from '@/data/server-model';
import { UserProvider } from '@/data/user';
import { createDefaultNetwork, type ManagedNetwork } from '@/lib/network-schema';
import type { ProviderName } from '@/lib/mserve-schema';
import { createProvider } from '@/lib/server-provider';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import ServerSettingsPanel from './server-settings-panel';

const state: { networks: ManagedNetwork[]; servers: Server[] } = { networks: [], servers: [] };
const removeServer = vi.fn();

vi.mock('@/data/networks', () => ({ useNetworks: () => ({ networks: state.networks }) }));
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ servers: state.servers, removeServer, updateServer: vi.fn() }),
}));
const makeServer = (id: string, provider: ProviderName): Server =>
	normalizeServer({
		id,
		name: id,
		directory: `C:/servers/${id}`,
		status: 'offline',
		provider: createProvider(provider),
		custom_flags: [],
		stats: {},
	} as unknown as Server);

const proxy = makeServer('proxy', 'velocity');
const lobby = makeServer('lobby', 'paper');
const loner = makeServer('loner', 'paper');

const renderPanel = (server: Server) =>
	render(
		<UserProvider>
			<MemoryRouter initialEntries={[`/servers/${server.id}/settings#danger-zone`]}>
				<ServerSettingsPanel
					server={server}
					clearTerminalSession={vi.fn()}
					javaRuntimes={[]}
					isBusy={false}
					setIsBusy={vi.fn()}
					syncServerContents={async () => undefined}
				/>
			</MemoryRouter>
		</UserProvider>,
	);

const PROXY_NOTE = /The servers behind it keep their network settings/;
const BACKEND_NOTE = /It keeps its network settings/;

const open = (button: 'Remove Server' | 'Delete Server') =>
	fireEvent.click(screen.getByRole('button', { name: button }));
const confirm = async (button: 'Remove Server' | 'Delete Server') => {
	await act(async () => {
		fireEvent.click(screen.getByRole('button', { name: button }));
	});
};

beforeEach(() => {
	removeServer.mockClear();
	mockInvoke('scan_managed_server_config_files', () => []);
	mockInvoke('get_pending_settings', () => ({ count: 0 }));
	state.servers = [proxy, lobby, loner];
	state.networks = [
		{
			...createDefaultNetwork('Net'),
			proxyServerId: 'proxy',
			members: [{ serverId: 'lobby', host: '127.0.0.1', port: 25566, inTry: true, tryIndex: 0 }],
		},
	];
});

describe('Remove from mserve', () => {
	it.each([
		['a proxy', proxy, PROXY_NOTE],
		['a backend', lobby, BACKEND_NOTE],
	])('says what %s leaves behind, and only takes it off the list', async (_label, server, note) => {
		renderPanel(server);
		open('Remove Server');
		expect(screen.getByRole('alertdialog')).toHaveTextContent(note);

		await confirm('Remove Server');

		expect(removeServer).toHaveBeenCalledWith(server.id);
		expect(invokeMock.mock.calls.filter(([command]) => /^(write|set|delete)_/.test(command))).toEqual([]);
	});

	it('says nothing about networks for a server in none', () => {
		renderPanel(loner);
		open('Remove Server');
		expect(screen.getByRole('alertdialog')).not.toHaveTextContent(/network settings/);
	});
});

describe('Delete server', () => {
	it.each([
		['a proxy', proxy],
		['a backend', lobby],
	])('says the folder of %s is gone', async (_label, server) => {
		renderPanel(server);
		open('Delete Server');
		expect(screen.getByRole('alertdialog')).not.toHaveTextContent(/network settings/);

		await confirm('Delete Server');

		expect(removeServer).toHaveBeenCalledWith(server.id, { folderDeleted: true });
	});
});
