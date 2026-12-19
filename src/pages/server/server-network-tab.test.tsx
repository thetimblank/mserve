import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter, Route, Routes, useLocation } from 'react-router-dom';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import ServerNetworkTab from './server-network-tab';

const state: { networks: ManagedNetwork[]; servers: Server[]; networksReady: boolean } = {
	networks: [],
	servers: [],
	networksReady: true,
};
const controls = { isBusy: false, start: vi.fn(), stop: vi.fn(), sleep: vi.fn(), restart: vi.fn(), forceKill: vi.fn() };

vi.mock('@/data/networks', () => ({
	useNetworks: () => ({ networks: state.networks, isReady: state.networksReady }),
}));
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ servers: state.servers }),
}));
vi.mock('@/hooks/use-server-controls', () => ({ useServerControls: () => controls }));

const makeServer = (id: string, over: Partial<Server> = {}): Server =>
	({
		id,
		name: id,
		status: 'offline',
		provider: { name: 'paper', minecraft_version: '1.21.4' },
		stats: {},
		...over,
	}) as Server;

const member = (serverId: string, tryIndex: number, inTry = true): NetworkMember => ({
	serverId,
	host: '127.0.0.1',
	port: 25566 + tryIndex,
	inTry,
	tryIndex,
});

const proxy = makeServer('proxy', { provider: { name: 'velocity' } as Server['provider'] });

const LocationProbe = () => {
	const location = useLocation();
	return <output data-testid='location'>{`${location.pathname} ${JSON.stringify(location.state ?? null)}`}</output>;
};

const renderTab = () =>
	render(
		<MemoryRouter initialEntries={['/servers/proxy/network']}>
			<Routes>
				<Route path='/servers/:id/network' element={<ServerNetworkTab server={proxy} />} />
				<Route path='*' element={<LocationProbe />} />
			</Routes>
		</MemoryRouter>,
	);

beforeEach(() => {
	state.networks = [];
	state.servers = [proxy];
	state.networksReady = true;
	Object.values(controls).forEach((value) => typeof value === 'function' && (value as ReturnType<typeof vi.fn>).mockClear());
	controls.isBusy = false;
});

describe('ServerNetworkTab', () => {
	it('shows the empty state with a link to create a network when the proxy has none', () => {
		renderTab();
		expect(screen.getByText("This proxy isn't part of a network yet")).toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: /Create a network/ }));
		expect(screen.getByTestId('location')).toHaveTextContent('/network');
	});

	it('renders nothing while networks are still loading', () => {
		state.networksReady = false;
		const { container } = renderTab();
		expect(container).toBeEmptyDOMElement();
	});

	it('lists one row per backend with status, version, address, players and try position', () => {
		state.networks = [
			{
				...createDefaultNetwork('Survival Network'),
				proxyServerId: 'proxy',
				members: [member('lobby', 0), member('survival', 1, false), member('creative', 2)],
			},
		];
		state.servers = [
			proxy,
			makeServer('lobby', { status: 'online', stats: { players_online: 4, players_max: 20 } as Server['stats'] }),
			makeServer('survival'),
			makeServer('creative'),
		];
		renderTab();

		expect(screen.getByRole('heading', { name: 'Survival Network' })).toBeInTheDocument();
		const rows = screen.getAllByRole('listitem');
		expect(rows).toHaveLength(3);

		const lobby = within(rows[0]);
		expect(lobby.getByText('lobby')).toBeInTheDocument();
		expect(lobby.getByText(/Paper · 1\.21\.4/)).toBeInTheDocument();
		expect(lobby.getByText('Online')).toBeInTheDocument();
		expect(lobby.getByText('4/20')).toBeInTheDocument();
		expect(lobby.getByText('127.0.0.1:25566')).toBeInTheDocument();
		expect(lobby.getByText('In try list #1')).toBeInTheDocument();

		expect(within(rows[1]).getByText('In try list #2')).toBeInTheDocument();
		// The backend left out of the try list comes last and has no badge.
		expect(within(rows[2]).getByText('survival')).toBeInTheDocument();
		expect(within(rows[2]).queryByText(/In try list/)).not.toBeInTheDocument();
	});

	it('opens the network page with the network id', () => {
		const net = { ...createDefaultNetwork('Net'), proxyServerId: 'proxy', members: [] };
		state.networks = [net];
		renderTab();
		fireEvent.click(screen.getByRole('link', { name: /Open in Server Networks/ }));
		expect(screen.getByTestId('location')).toHaveTextContent(`/network {"networkId":"${net.id}"}`);
	});

	it('offers Open, plus Serve for an offline backend and Stop for an online one', () => {
		state.networks = [
			{ ...createDefaultNetwork('Net'), proxyServerId: 'proxy', members: [member('lobby', 0), member('survival', 1)] },
		];
		state.servers = [proxy, makeServer('lobby', { status: 'online' }), makeServer('survival')];
		renderTab();
		const [online, offline] = screen.getAllByRole('listitem');

		expect(within(online).getByRole('link', { name: /Open/ })).toHaveAttribute('href', '/servers/lobby');
		fireEvent.click(within(online).getByRole('button', { name: /Stop/ }));
		expect(controls.stop).toHaveBeenCalledTimes(1);

		fireEvent.click(within(offline).getByRole('button', { name: /Serve/ }));
		expect(controls.start).toHaveBeenCalledTimes(1);
	});

	it('shows no start or stop button while a backend is stopping', () => {
		state.networks = [{ ...createDefaultNetwork('Net'), proxyServerId: 'proxy', members: [member('lobby', 0)] }];
		state.servers = [proxy, makeServer('lobby', { status: 'closing' })];
		renderTab();
		const [row] = screen.getAllByRole('listitem');
		expect(within(row).queryByRole('button')).not.toBeInTheDocument();
		expect(within(row).getByRole('link', { name: /Open/ })).toBeInTheDocument();
	});

	it('notes when the network has no backends yet', () => {
		state.networks = [{ ...createDefaultNetwork('Net'), proxyServerId: 'proxy', members: [] }];
		renderTab();
		expect(screen.getByText('No backend servers yet')).toBeInTheDocument();
	});
});
