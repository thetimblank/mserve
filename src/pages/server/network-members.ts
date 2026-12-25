import type { Server } from '@/data/servers';
import type { ManagedNetwork, NetworkMember } from '@/lib/network-schema';

/** One backend of a proxy's network, ready to render as a row. */
export type NetworkMemberRow = {
	server: Server;
	member: NetworkMember;
	/** 1-based position in the proxy's `try` list, or null when the backend isn't in it. */
	tryPosition: number | null;
};

/** The network a proxy server fronts (`proxyServerId` is that server), if any. */
export const findProxyNetwork = (networks: ManagedNetwork[], proxyServerId: string): ManagedNetwork | null =>
	networks.find((network) => network.proxyServerId === proxyServerId) ?? null;

/**
 * The members of a network as rows, in card order (`tryIndex`), which is the
 * order of the proxy's try list. The try position counts only backends that are
 * in the list. Members whose server no longer exists are skipped.
 */
export const getNetworkMemberRows = (network: ManagedNetwork, servers: Server[]): NetworkMemberRow[] => {
	const byId = new Map(servers.map((server) => [server.id, server]));

	const rows: NetworkMemberRow[] = [];
	let tried = 0;
	for (const member of [...network.members].sort((left, right) => left.tryIndex - right.tryIndex)) {
		const server = byId.get(member.serverId);
		if (!server) continue;
		rows.push({ server, member, tryPosition: member.inTry ? (tried += 1) : null });
	}
	return rows;
};

/** `x/y` while online, an en dash placeholder otherwise (the stats are stale offline). */
export const getPlayersLabel = (server: Server): string =>
	server.status === 'online' ? `${server.stats.players_online ?? 0}/${server.stats.players_max ?? 0}` : '–';
