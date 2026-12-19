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
 * The members of a network as rows: try-list backends first in `try` order, then
 * the rest in `tryIndex` order. The try position counts only backends that are
 * in the list, so it matches what the generated `velocity.toml` `try` holds even
 * when a backend in between was left out. Members whose server no longer exists
 * are skipped.
 */
export const getNetworkMemberRows = (network: ManagedNetwork, servers: Server[]): NetworkMemberRow[] => {
	const byId = new Map(servers.map((server) => [server.id, server]));
	const ordered = [...network.members].sort((left, right) => left.tryIndex - right.tryIndex);
	const tried = ordered.filter((member) => member.inTry);
	const untried = ordered.filter((member) => !member.inTry);

	const rows: NetworkMemberRow[] = [];
	for (const member of [...tried, ...untried]) {
		const server = byId.get(member.serverId);
		if (!server) continue;
		rows.push({ server, member, tryPosition: member.inTry ? tried.indexOf(member) + 1 : null });
	}
	return rows;
};

/** `x/y` while online, an en dash placeholder otherwise (the stats are stale offline). */
export const getPlayersLabel = (server: Server): string =>
	server.status === 'online' ? `${server.stats.players_online ?? 0}/${server.stats.players_max ?? 0}` : '–';
