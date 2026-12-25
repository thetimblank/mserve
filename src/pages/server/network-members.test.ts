import { describe, expect, it } from 'vitest';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import { findProxyNetwork, getNetworkMemberRows, getPlayersLabel } from './network-members';

const server = (id: string, over: Partial<Server> = {}): Server =>
	({ id, name: id, status: 'offline', stats: {}, ...over }) as Server;

const member = (serverId: string, tryIndex: number, inTry = true): NetworkMember => ({
	serverId,
	host: '127.0.0.1',
	port: 25566 + tryIndex,
	inTry,
	tryIndex,
});

const network = (members: NetworkMember[], proxyServerId: string | null = 'proxy'): ManagedNetwork => ({
	...createDefaultNetwork('Net'),
	proxyServerId,
	members,
});

describe('findProxyNetwork', () => {
	it('finds the network a proxy fronts', () => {
		const a = network([], 'proxy-a');
		const b = network([], 'proxy-b');
		expect(findProxyNetwork([a, b], 'proxy-b')).toBe(b);
	});

	it('does not treat a backend as the proxy, and returns null when there is no network', () => {
		const net = network([member('lobby', 0)], 'proxy');
		expect(findProxyNetwork([net], 'lobby')).toBeNull();
		expect(findProxyNetwork([], 'proxy')).toBeNull();
	});
});

describe('getNetworkMemberRows', () => {
	const servers = [server('lobby'), server('survival'), server('creative'), server('proxy')];

	it('is empty for a network without members', () => {
		expect(getNetworkMemberRows(network([]), servers)).toEqual([]);
	});

	it('orders by try index and numbers the try list from 1', () => {
		const rows = getNetworkMemberRows(
			network([member('creative', 2), member('lobby', 0), member('survival', 1)]),
			servers,
		);
		expect(rows.map((row) => [row.server.id, row.tryPosition])).toEqual([
			['lobby', 1],
			['survival', 2],
			['creative', 3],
		]);
	});

	it('numbers only backends in the try list, so a skipped one leaves no gap', () => {
		const rows = getNetworkMemberRows(
			network([member('lobby', 0), member('survival', 1, false), member('creative', 2)]),
			servers,
		);
		expect(rows.map((row) => [row.server.id, row.tryPosition])).toEqual([
			['lobby', 1],
			['survival', null],
			['creative', 2],
		]);
	});

	it('skips members whose server no longer exists', () => {
		const rows = getNetworkMemberRows(network([member('ghost', 0), member('lobby', 1)]), servers);
		expect(rows.map((row) => row.server.id)).toEqual(['lobby']);
		// The config never lists a server that is gone, so it takes no number.
		expect(rows[0].tryPosition).toBe(1);
	});

	it('carries the member host and port through', () => {
		const [row] = getNetworkMemberRows(network([{ ...member('lobby', 0), host: 'play.local', port: 30001 }]), servers);
		expect(`${row.member.host}:${row.member.port}`).toBe('play.local:30001');
	});
});

describe('getPlayersLabel', () => {
	it('shows x/y while online', () => {
		expect(
			getPlayersLabel(server('a', { status: 'online', stats: { players_online: 3, players_max: 20 } as Server['stats'] })),
		).toBe('3/20');
	});

	it('falls back to 0 when the counts are unknown while online', () => {
		expect(getPlayersLabel(server('a', { status: 'online' }))).toBe('0/0');
	});

	it('shows a placeholder when not online', () => {
		expect(
			getPlayersLabel(server('a', { status: 'offline', stats: { players_online: 3, players_max: 20 } as Server['stats'] })),
		).toBe('–');
	});
});
