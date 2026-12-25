import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import { createFakeServerFiles } from '@/test/fake-server-files';
import { fakeStores, resetFakeStores, setFakeStores } from '@/test/fake-network-stores';
import { NetworkSyncProvider, useNetworkSync } from './network-sync';

vi.mock('@/data/networks', async () => ({
	useNetworks: (await import('@/test/fake-network-stores')).useFakeNetworks,
}));
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: (await import('@/test/fake-network-stores')).useFakeServers,
}));

const server = (id: string, provider = 'paper'): Server =>
	({
		id,
		name: id,
		directory: `C:/servers/${id}`,
		provider: { name: provider, minecraft_version: '1.21.4' },
		status: 'offline',
	}) as Server;

const member = (serverId: string, tryIndex: number): NetworkMember => ({
	serverId,
	alias: serverId,
	host: '127.0.0.1',
	port: 25566 + tryIndex,
	inTry: true,
	tryIndex,
	original: { onlineMode: true, serverIp: '', port: 25565 },
});

const net: ManagedNetwork = {
	...createDefaultNetwork('Net'),
	proxyServerId: 'proxy',
	members: [member('lobby', 0), member('sky', 1)],
};

const servers = [server('proxy', 'velocity'), server('lobby'), server('sky')];
let fake: ReturnType<typeof createFakeServerFiles>;

const render = () => renderHook(() => useNetworkSync(), { wrapper: NetworkSyncProvider });

beforeEach(() => {
	resetFakeStores();
	fake = createFakeServerFiles();
	fake.install();
	for (const id of ['lobby', 'sky']) fake.files.set(`C:/servers/${id}/server.properties`, 'online-mode=true\n');
});

describe('NetworkSyncProvider', () => {
	it('writes nothing for a network until it is edited', async () => {
		setFakeStores({ servers, networks: [net] });
		render();
		await act(async () => undefined);
		expect(fake.writes).toEqual([]);
	});

	it('keeps a partial failure visible and writes the rest on retry', async () => {
		setFakeStores({ servers, networks: [net] });
		fake.broken.add('C:/servers/lobby/server.properties');
		const { result } = render();

		await act(async () => {
			await expect(result.current.editNetwork(net.id, (current) => current)).rejects.toThrow('access denied');
		});
		expect(result.current.saveStateOf(net.id)).toMatchObject({ status: 'failed' });
		expect(result.current.saveStateOf(net.id).error).toContain('lobby, server.properties');

		fake.broken.clear();
		fake.writes.length = 0;
		await act(async () => {
			await result.current.syncNetwork(net.id);
		});
		expect(fake.writes).toEqual(['C:/servers/lobby/server.properties']);
		expect(result.current.saveStateOf(net.id).error).toBeNull();
	});

	it('runs saves one after another, the second seeing the first', async () => {
		setFakeStores({ servers, networks: [net] });
		const { result } = render();

		await act(async () => {
			await Promise.all([
				result.current.editNetwork(net.id, (current) => ({ ...current, basePort: 25590 })),
				result.current.editNetwork(net.id, (current) => ({
					...current,
					members: current.members.map((entry) => ({ ...entry, inTry: entry.serverId === 'sky' })),
				})),
			]);
		});

		const config = fake.read('C:/servers/proxy/velocity.toml') ?? '';
		expect(config).toContain('0.0.0.0:25590');
		expect(config.replace(/\s/g, '')).toContain('try=["sky"]');
		expect(fakeStores.servers[0].telemetry_port).toBe(25590);
	});

	it('takes a deleted server out, but not before both lists have loaded', async () => {
		setFakeStores({ servers, networks: [net], networksReady: false });
		const { result } = render();
		await act(async () => {
			await result.current.syncNetwork(net.id);
		});

		act(() => setFakeStores({ networksReady: true }));
		act(() => setFakeStores({ servers: [servers[0], servers[1]] }));

		await waitFor(() => expect(fake.read('C:/servers/proxy/velocity.toml')).not.toContain('sky'));
		await waitFor(() => expect(fakeStores.networks[0].removed ?? []).toEqual([]));
		expect(fakeStores.networks[0].members.map((entry) => entry.serverId)).toEqual(['lobby']);
	});

	it('restores the backends of a deleted proxy and forgets the network', async () => {
		setFakeStores({ servers, networks: [net] });
		const { result } = render();
		await act(async () => {
			await result.current.syncNetwork(net.id);
		});
		expect(fake.read('C:/servers/lobby/server.properties')).toContain('online-mode=false');

		act(() => setFakeStores({ servers: [servers[1], servers[2]] }));

		await waitFor(() => expect(fakeStores.networks).toEqual([]));
		expect(fake.read('C:/servers/lobby/server.properties')).toContain('online-mode=true');
		expect(fake.read('C:/servers/sky/server.properties')).toContain('online-mode=true');
	});

	it('leaves the records alone while there are no servers at all', async () => {
		setFakeStores({ servers: [], networks: [net] });
		render();
		await act(async () => undefined);
		expect(fakeStores.networks).toEqual([net]);
	});
});
