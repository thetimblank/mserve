import { describe, expect, it } from 'vitest';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import {
	addMember,
	createProxyNetwork,
	findConfiguredBackends,
	getAddEligibility,
	getPublicPortProblem,
	pickBackendPort,
	pruneNetwork,
	removeMembers,
	reorderMembers,
} from './membership';
import type { ProxyConfig } from './proxy-config';

const server = (id: string, provider = 'paper', name = id): Server =>
	({ id, name, directory: `C:/servers/${id}`, provider: { name: provider }, status: 'offline' }) as Server;

const member = (serverId: string, tryIndex: number, port = 25566 + tryIndex): NetworkMember => ({
	serverId,
	alias: serverId,
	host: '127.0.0.1',
	port,
	inTry: true,
	tryIndex,
	original: { onlineMode: true, serverIp: '', port: 25565 },
});

const network = (members: NetworkMember[], over: Partial<ManagedNetwork> = {}): ManagedNetwork => ({
	...createDefaultNetwork('Net'),
	proxyServerId: 'proxy',
	members,
	...over,
});

const proxy = server('proxy', 'velocity');

describe('getAddEligibility', () => {
	it('refuses proxies and servers behind a proxy that still exists', () => {
		const other = network([member('lobby', 0)], { proxyServerId: 'other' });
		const servers = [server('lobby'), server('other', 'velocity')];

		expect(getAddEligibility(server('bungee', 'bungeecord'), [], servers)).toMatchObject({ eligible: false });
		expect(getAddEligibility(servers[0], [other], servers)).toEqual({
			eligible: false,
			reason: 'Already behind other.',
		});
		// The other proxy is gone, so its old backend is free.
		expect(getAddEligibility(servers[0], [other], [servers[0]])).toEqual({ eligible: true });
	});
});

describe('pickBackendPort', () => {
	it('keeps a free port and moves off a taken one', () => {
		expect(pickBackendPort(25570, 25565, new Set())).toBe(25570);
		expect(pickBackendPort(25565, 25565, new Set([25566]))).toBe(25567);
	});
});

describe('addMember and removeMembers', () => {
	it('remembers what a removed backend had, and keeps it when it returns', () => {
		const removed = removeMembers(network([member('lobby', 0)]), ['lobby']);
		expect(removed.members).toEqual([]);
		expect(removed.removed).toMatchObject([{ serverId: 'lobby', alias: 'lobby', port: 25566 }]);

		const back = addMember(removed, { serverId: 'lobby', alias: 'new-name', port: 25570, original: null });
		expect(back.removed).toEqual([]);
		expect(back.members[0]).toMatchObject({ alias: 'lobby', original: { port: 25565 }, port: 25570 });
	});

	it('reorders by card position', () => {
		const next = reorderMembers(network([member('a', 0), member('b', 1)]), ['b', 'a']);
		expect(next.members.map((entry) => [entry.serverId, entry.tryIndex])).toEqual([
			['b', 0],
			['a', 1],
		]);
	});
});

describe('findConfiguredBackends', () => {
	const config: ProxyConfig = {
		exists: true,
		port: 25565,
		onlineMode: true,
		servers: [
			{ name: 'lobby', address: '127.0.0.1:30066' },
			{ name: 'sky', address: 'localhost:25570' },
			{ name: 'hub', address: '127.0.0.1:25571' },
			{ name: 'remote', address: 'mc.example.com:25572' },
		],
		tryOrder: ['hub', 'sky'],
	};
	const candidate = (id: string, port: number) => ({ server: server(id), port, serverIp: '' });

	it('brings in the entries that are servers mserve manages, in try order', () => {
		const found = findConfiguredBackends('velocity', config, [
			candidate('skyblock', 25570),
			candidate('main', 25571),
			candidate('far', 25572),
		]);
		expect(found.map((backend) => [backend.server.id, backend.alias, backend.inTry])).toEqual([
			['main', 'hub', true],
			['skyblock', 'sky', true],
		]);
	});

	it('does not match a stock entry by port alone', () => {
		expect(findConfiguredBackends('velocity', config, [candidate('survival', 30066)])).toEqual([]);
		expect(findConfiguredBackends('velocity', config, [candidate('lobby', 30066)])).toHaveLength(1);
	});

	it('makes a record that keeps the port, the secret and the order', () => {
		const backends = findConfiguredBackends('velocity', config, [candidate('main', 25571)]);
		const record = createProxyNetwork(proxy, { port: 25580, secret: 'abc\n' }, backends);
		expect(record).toMatchObject({
			proxyServerId: 'proxy',
			basePort: 25580,
			forwarding: { secret: 'abc' },
			members: [{ serverId: 'main', alias: 'hub', port: 25571, original: null, tryIndex: 0 }],
		});
	});
});

describe('getPublicPortProblem', () => {
	it('rejects a bad value and a backend port', () => {
		const net = network([member('lobby', 0)]);
		expect(getPublicPortProblem('abc', net, [])).toContain('1 to 65535');
		expect(getPublicPortProblem('70000', net, [])).toContain('1 to 65535');
		expect(getPublicPortProblem('25566', net, [server('lobby')])).toBe('Port 25566 is used by lobby.');
		expect(getPublicPortProblem('25565', net, [])).toBeNull();
	});
});

describe('pruneNetwork', () => {
	const existing = (...ids: string[]) => (id: string) => ids.includes(id);
	const deleted = existing;
	const nothingDeleted = () => false;
	const net = network([member('lobby', 0), member('sky', 1)]);

	it('leaves a network whose servers all exist', () => {
		expect(pruneNetwork(net, existing('proxy', 'lobby', 'sky'), nothingDeleted)).toBeNull();
	});

	it('takes a deleted backend out of the proxy config', () => {
		const pruned = pruneNetwork(net, existing('proxy', 'lobby'), deleted('sky'));
		expect(pruned?.sync).toBe(true);
		expect(pruned?.next?.members.map((entry) => entry.serverId)).toEqual(['lobby']);
		expect(pruned?.next?.removed).toMatchObject([{ serverId: 'sky', proxyOnly: true }]);
		expect(pruned?.next?.remembered).toBeUndefined();
	});

	it('only takes a backend that left mserve out of the record, and remembers it', () => {
		const pruned = pruneNetwork(net, existing('proxy', 'lobby'), nothingDeleted);
		expect(pruned?.sync).toBe(false);
		expect(pruned?.next?.members.map((entry) => entry.serverId)).toEqual(['lobby']);
		expect(pruned?.next?.removed).toBeUndefined();
		expect(pruned?.next?.remembered).toEqual([
			{ serverId: 'sky', alias: 'sky', port: 25567, original: net.members[1].original },
		]);
	});

	it('restores the backends of a deleted proxy', () => {
		const pruned = pruneNetwork(net, existing('lobby', 'sky'), deleted('proxy'));
		expect(pruned?.sync).toBe(true);
		expect(pruned?.next).toMatchObject({ proxyServerId: null, deleting: true, members: [] });
		expect(pruned?.next?.removed?.map((entry) => entry.serverId)).toEqual(['lobby', 'sky']);
	});

	it('keeps the members and their old values when the proxy only left mserve', () => {
		const pruned = pruneNetwork(net, existing('lobby'), nothingDeleted);
		expect(pruned?.sync).toBe(false);
		expect(pruned?.next).toMatchObject({ proxyServerId: null });
		expect(pruned?.next?.members).toEqual([net.members[0]]);
		expect(pruned?.next?.remembered?.map((entry) => entry.serverId)).toEqual(['sky']);
		expect(pruned?.next?.deleting).toBeUndefined();
	});

	it('gives a backend that returns its name and old values back', () => {
		const pruned = pruneNetwork(net, existing('proxy', 'lobby'), nothingDeleted)?.next as ManagedNetwork;
		const back = addMember(pruned, { serverId: 'sky', alias: 'sky-2', port: 25567, original: null });
		expect(back.members[1]).toMatchObject({ alias: 'sky', original: net.members[1].original });
		expect(back.remembered).toEqual([]);
	});
});
