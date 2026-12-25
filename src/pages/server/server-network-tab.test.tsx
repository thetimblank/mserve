import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';

import { NetworkSyncProvider } from '@/data/network-sync';
import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import { createFakeServerFiles } from '@/test/fake-server-files';
import { fakeStores, resetFakeStores, setFakeStores } from '@/test/fake-network-stores';
import ServerNetworkTab from './server-network-tab';

const controls = { isBusy: false, start: vi.fn(), stop: vi.fn(), sleep: vi.fn(), restart: vi.fn(), forceKill: vi.fn() };

vi.mock('@/data/networks', async () => ({
	useNetworks: (await import('@/test/fake-network-stores')).useFakeNetworks,
}));
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: (await import('@/test/fake-network-stores')).useFakeServers,
}));
vi.mock('@/data/user', () => ({ useExperience: () => ({ isAdvanced: false }) }));
vi.mock('@/data/java-download', () => ({ useServerJavaResolver: () => async () => 'java' }));
vi.mock('@/hooks/use-server-controls', () => ({ useServerControls: () => controls }));

const makeServer = (id: string, over: Partial<Server> = {}): Server =>
	({
		id,
		name: id,
		directory: `C:/servers/${id}`,
		status: 'offline',
		provider: { name: 'paper', minecraft_version: '1.21.4' },
		stats: {},
		...over,
	}) as Server;

const member = (serverId: string, tryIndex: number, inTry = true): NetworkMember => ({
	serverId,
	alias: serverId,
	host: '127.0.0.1',
	port: 25566 + tryIndex,
	inTry,
	tryIndex,
	original: { onlineMode: true, serverIp: '', port: 25565 },
});

const proxy = makeServer('proxy', { provider: { name: 'velocity' } as Server['provider'] });
const servers = [proxy, makeServer('lobby'), makeServer('survival')];

const network = (members: NetworkMember[]): ManagedNetwork => ({
	...createDefaultNetwork('Main network'),
	proxyServerId: 'proxy',
	members,
});

let fake: ReturnType<typeof createFakeServerFiles>;

const LocationProbe = () => {
	const location = useLocation();
	return <output data-testid='location'>{`${location.pathname} ${JSON.stringify(location.state ?? null)}`}</output>;
};

const renderTab = () =>
	render(
		<NetworkSyncProvider>
			<MemoryRouter initialEntries={['/servers/proxy/network']}>
				<Routes>
					<Route path='/servers/:id/network' element={<ServerNetworkTab server={proxy} />} />
					<Route path='*' element={<LocationProbe />} />
				</Routes>
			</MemoryRouter>
		</NetworkSyncProvider>,
	);

const config = () => (fake.read('C:/servers/proxy/velocity.toml') ?? '').replace(/\s/g, '');

beforeEach(() => {
	resetFakeStores();
	setFakeStores({ servers });
	fake = createFakeServerFiles();
	fake.install();
	for (const id of ['lobby', 'survival']) {
		fake.files.set(`C:/servers/${id}/server.properties`, 'server-port=25565\nonline-mode=true\n');
	}
});

describe('ServerNetworkTab setup', () => {
	it('takes the port and the known backends from the proxy config, in try order', async () => {
		fake.files.set('C:/servers/lobby/server.properties', 'server-port=25571\nonline-mode=true\n');
		fake.files.set('C:/servers/survival/server.properties', 'server-port=25572\nonline-mode=true\n');
		fake.files.set(
			'C:/servers/proxy/velocity.toml',
			'bind = "0.0.0.0:25599"\n\n[servers]\nsmp = "127.0.0.1:25572"\nhub = "127.0.0.1:25571"\ntry = ["hub", "smp"]\n\n[forced-hosts]\n',
		);
		renderTab();

		expect(await screen.findByText('25599')).toBeInTheDocument();
		expect(screen.getByText('lobby (port 25571)')).toBeInTheDocument();
		expect(fake.writes).toEqual([]);

		fireEvent.click(screen.getByRole('button', { name: /Set up network/ }));

		await waitFor(() => expect(fakeStores.networks).toHaveLength(1));
		expect(fakeStores.networks[0]).toMatchObject({ proxyServerId: 'proxy', basePort: 25599 });
		expect(fakeStores.networks[0].members.map((entry) => [entry.serverId, entry.alias])).toEqual([
			['lobby', 'hub'],
			['survival', 'smp'],
		]);
		await waitFor(() => expect(fake.read('C:/servers/lobby/server.properties')).toContain('online-mode=false'));
	});
});

describe('ServerNetworkTab list', () => {
	it('shows the backends in card order with the address players join', async () => {
		setFakeStores({ networks: [network([member('survival', 0), member('lobby', 1, false)])] });
		renderTab();

		expect(screen.getByText('localhost:25565')).toBeInTheDocument();
		const cards = screen.getAllByRole('listitem').filter((item) => within(item).queryByText('In try list'));
		expect(cards.map((card) => within(card).getByRole('button', { name: /^Reorder/ }).getAttribute('aria-label'))).toEqual(
			['Reorder survival', 'Reorder lobby'],
		);
		expect(within(cards[0]).getByText('1')).toBeInTheDocument();
		expect(within(cards[1]).getByText('–', { selector: '[title="Not in the try list"]' })).toBeInTheDocument();
		await screen.findByText("Some server files don't match this list.");
		expect(fake.writes).toEqual([]);
	});

	it('saves as soon as a backend leaves the try list, writing only the proxy config', async () => {
		setFakeStores({ networks: [network([member('lobby', 0), member('survival', 1)])] });
		renderTab();
		fireEvent.click(await screen.findByRole('button', { name: /Update files/ }));
		await waitFor(() => expect(screen.queryByText("Some server files don't match this list.")).toBeNull());
		await waitFor(() => expect(config()).toContain('try=["lobby","survival"]'));
		fake.writes.length = 0;

		fireEvent.click(screen.getAllByRole('checkbox', { name: 'In try list' })[0]);

		await waitFor(() => expect(config()).toContain('try=["survival"]'));
		expect(fake.writes).toEqual(['C:/servers/proxy/velocity.toml']);
	});

	it('says what removing restores, then restores it', async () => {
		setFakeStores({ networks: [network([member('lobby', 0), member('survival', 1)])] });
		renderTab();
		fireEvent.click(await screen.findByRole('button', { name: /Update files/ }));
		await waitFor(() => expect(config()).toContain('survival='));

		fireEvent.click(screen.getByRole('button', { name: 'Remove survival from the network' }));
		expect(screen.getByRole('alertdialog')).toHaveTextContent('online-mode goes back to true');
		fireEvent.click(screen.getByRole('button', { name: 'Remove' }));

		await waitFor(() => expect(config()).not.toContain('survival'));
		expect(fake.read('C:/servers/survival/server.properties')).toContain('online-mode=true');
	});

	it('marks what waits for a restart while a server runs', async () => {
		const running = servers.map((server) => (server.id === 'lobby' ? { ...server, status: 'online' as const } : server));
		setFakeStores({ servers: running, networks: [network([member('lobby', 0)])] });
		fake.running.add('C:/servers/lobby');
		renderTab();

		fireEvent.click(await screen.findByRole('button', { name: /Update files/ }));

		expect(await screen.findByText(/Restart lobby to apply the changes/)).toBeInTheDocument();
		expect(screen.getByText('Pending')).toBeInTheDocument();
		expect(fake.files.get('C:/servers/lobby/server.properties')).toContain('online-mode=true');
	});

	it('shows a failed save with a retry, not a success', async () => {
		setFakeStores({ networks: [network([member('lobby', 0)])] });
		fake.broken.add('C:/servers/lobby/server.properties');
		renderTab();

		fireEvent.click(await screen.findByRole('button', { name: /Update files/ }));

		expect(await screen.findByRole('alert')).toHaveTextContent('access denied');
		expect(screen.getByTestId('auto-save-status')).toHaveTextContent('Not saved');

		fake.broken.clear();
		await act(async () => {
			fireEvent.click(within(screen.getByRole('alert')).getByRole('button', { name: /Retry/ }));
		});
		await waitFor(() => expect(screen.queryByRole('alert')).toBeNull());
	});

	it('shows servers that cannot be added with the reason, and states the changes before adding', async () => {
		setFakeStores({
			servers: [...servers, makeServer('bungee', { provider: { name: 'bungeecord' } as Server['provider'] })],
			networks: [network([member('lobby', 0)])],
		});
		renderTab();

		fireEvent.click(screen.getByRole('button', { name: 'Add server' }));
		const dialog = screen.getByRole('dialog');
		expect(within(dialog).getByRole('button', { name: /bungee/ })).toBeDisabled();
		expect(within(dialog).getByText("A proxy can't sit behind another proxy.")).toBeInTheDocument();

		fireEvent.click(within(dialog).getByRole('button', { name: /survival/ }));
		expect(await screen.findByText(/online-mode turns off/)).toBeInTheDocument();
		expect(fake.writes).toEqual([]);

		fireEvent.click(screen.getByRole('button', { name: /Add to network/ }));
		await waitFor(() => expect(config()).toContain('survival='));
		expect(fakeStores.networks[0].members.map((entry) => entry.serverId)).toEqual(['lobby', 'survival']);
	});

	it('sends "Create a new server" to the wizard', () => {
		setFakeStores({ networks: [network([])] });
		renderTab();

		fireEvent.click(screen.getAllByRole('button', { name: 'Add server' })[0]);
		fireEvent.click(screen.getByRole('button', { name: /Create a new server/ }));

		expect(screen.getByTestId('location')).toHaveTextContent('/servers/new {"provider":"paper"}');
	});
});
