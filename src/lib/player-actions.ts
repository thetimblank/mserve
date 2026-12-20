/**
 * What the Overview players panel shows: the `get_online_players` result and
 * its Banned list. The actions on players live in the Toybox registry
 * (`lib/toybox/actions.ts`).
 */

/** One online player, as `get_online_players` reports it. */
export type OnlinePlayer = {
	name: string;
	isOp: boolean;
	isWhitelisted: boolean;
};

/** The `get_online_players` result. */
export type OnlinePlayers = {
	online: number;
	max: number;
	players: OnlinePlayer[];
	/** `null` when the server didn't answer the game rule query. */
	keepInventory: boolean | null;
	/** The rule name the server understood (`keepInventory` before 1.21.11). */
	keepInventoryRule: string | null;
	/** Banned player names, from `banned-players.json`. */
	banned: string[];
	/** The addresses in `banned-ips.json`, with the player's name when mserve made the ban. */
	ipBans: IpBan[];
};

/** One IP ban, as `get_online_players` reports it. */
export type IpBan = {
	ip: string;
	/** Who mserve banned it for (`.mserve-ip-bans.json`); unset for a ban made elsewhere. */
	name?: string;
};

/** One row of the players panel's Banned section. */
export type BannedEntry =
	| { kind: 'player'; key: string; name: string }
	| { kind: 'ip'; key: string; ip: string; name?: string };

/**
 * The Banned section: `banned-players.json` and `banned-ips.json` merged, name
 * bans first, each in file order. A player banned both ways has a row for each,
 * since each is lifted on its own (`pardon` and `pardon-ip`).
 */
export const buildBannedEntries = (
	banned: readonly string[] | undefined,
	ipBans: readonly IpBan[] | undefined,
): BannedEntry[] => [
	...(banned ?? []).map((name): BannedEntry => ({ kind: 'player', key: `player:${name}`, name })),
	...(ipBans ?? []).map(
		(ban): BannedEntry => ({ kind: 'ip', key: `ip:${ban.ip}`, ip: ban.ip, name: ban.name || undefined }),
	),
];

/** What an IP ban's row reads: "Steve · IP banned" when mserve knows the name, else `null` (show the IP). */
export const describeIpBan = (ban: { name?: string }): string | null =>
	ban.name ? `${ban.name} · IP banned` : null;
