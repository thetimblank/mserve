import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { toast } from 'sonner';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import { createFakeServerFiles } from '@/test/fake-server-files';
import { fakeStores, removeFakeServer, resetFakeStores, setFakeStores } from '@/test/fake-network-stores';
import { invokeMock } from '@/test/tauri-mock';
import { addMember, createProxyNetwork } from '@/lib/network/membership';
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

const writeCommands = () =>
	invokeMock.mock.calls.map(([command]) => command).filter((command) => /^(write|set|apply|discard)_/.test(command));

/** A network whose files are written, then forgotten by the mocks' call log. */
const renderWritten = async () => {
	setFakeStores({ servers, networks: [net] });
	const hook = render();
	await act(async () => {
		await hook.result.current.syncNetwork(net.id);
	});
	invokeMock.mockClear();
	fake.writes.length = 0;
	return hook;
};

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

	it('says when a file changed meanwhile was kept as a backup, also when another write failed (BUG-136)', async () => {
		const warned = vi.spyOn(toast, 'warning');
		setFakeStores({ servers, networks: [net] });
		fake.warnings.set('C:/servers/proxy/velocity.toml', 'Kept as velocity.toml.bak.');
		fake.warnings.set('C:/servers/lobby/config/paper-global.yml', 'Kept as config/paper-global.yml.bak.');
		fake.broken.add('C:/servers/sky/server.properties');
		const { result } = render();

		await act(async () => {
			await expect(result.current.syncNetwork(net.id)).rejects.toThrow('access denied');
		});

		const shown = warned.mock.calls.map(([message]) => String(message)).join('\n');
		expect(shown).toContain('proxy: Kept as velocity.toml.bak.');
		expect(shown).toContain('lobby: Kept as config/paper-global.yml.bak.');
		warned.mockRestore();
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
		act(() => removeFakeServer('sky', { folderDeleted: true }));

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

		act(() => removeFakeServer('proxy', { folderDeleted: true }));

		await waitFor(() => expect(fakeStores.networks).toEqual([]));
		expect(fake.read('C:/servers/lobby/server.properties')).toContain('online-mode=true');
		expect(fake.read('C:/servers/sky/server.properties')).toContain('online-mode=true');
	});

	it('writes no file when a backend is only removed from mserve', async () => {
		await renderWritten();

		await act(async () => removeFakeServer('sky'));

		expect(writeCommands()).toEqual([]);
		expect(fakeStores.networks[0].members.map((entry) => entry.serverId)).toEqual(['lobby']);
		expect(fakeStores.networks[0].remembered).toMatchObject([{ serverId: 'sky' }]);
	});

	it('keeps the entry of a removed backend through later saves, like a hand-added one', async () => {
		const { result } = await renderWritten();
		act(() => removeFakeServer('sky'));

		await act(async () => {
			await result.current.editNetwork(net.id, (current) => ({ ...current, basePort: 25590 }));
		});

		expect(fake.read('C:/servers/proxy/velocity.toml')).toContain('sky = "127.0.0.1:25567"');
		expect(fake.writes.some((path) => path.startsWith('C:/servers/sky/'))).toBe(false);
	});

	it('writes no file when the proxy is only removed from mserve, and keeps what its backends had', async () => {
		await renderWritten();

		await act(async () => removeFakeServer('proxy'));

		expect(writeCommands()).toEqual([]);
		expect(fakeStores.networks[0]).toMatchObject({ proxyServerId: null, members: net.members });
	});

	it('treats a server that vanishes for no stated reason as removed', async () => {
		await renderWritten();

		await act(async () => setFakeStores({ servers: [servers[1], servers[2]] }));

		expect(writeCommands()).toEqual([]);
	});

	it('carries the old values over when a re-imported proxy is set up again', async () => {
		const { result } = await renderWritten();
		await act(async () => removeFakeServer('proxy'));
		// Imported again: mserve.json gives it the same id.
		act(() => setFakeStores({ servers }));

		const record = createProxyNetwork(
			servers[0],
			{ port: 25565, secret: null },
			[{ server: servers[1], alias: 'lobby', host: '127.0.0.1', port: 25566, inTry: true }],
		);
		await act(async () => {
			await result.current.createNetwork(record);
		});

		const created = fakeStores.networks.find((network) => network.id === record.id) as ManagedNetwork;
		expect(created.members[0].original).toEqual(net.members[0].original);
		// The backend the config didn't bring along still has its values when it is added.
		await act(async () => {
			await result.current.editNetwork(record.id, (current) =>
				addMember(current, { serverId: 'sky', alias: 'sky', port: 25567, original: null }),
			);
		});
		const after = fakeStores.networks.find((network) => network.id === record.id) as ManagedNetwork;
		expect(after.members[1].original).toEqual(net.members[1].original);
		expect(fakeStores.networks).toHaveLength(1);
	});

	it('leaves the records alone while there are no servers at all', async () => {
		setFakeStores({ servers: [], networks: [net] });
		render();
		await act(async () => undefined);
		expect(fakeStores.networks).toEqual([net]);
	});
});
