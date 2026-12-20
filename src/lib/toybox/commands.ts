/**
 * Console command builders for the Toybox actions (`./actions.ts`). Every
 * builder validates its input and returns `null` instead of a command when the
 * input is unsafe, so a player name or broadcast text can never smuggle in a
 * second command.
 */
import { buildWhitelistAddCommand, isValidPlayerName } from '@/lib/console-events';
import { getPrimaryMinecraftVersion } from '@/lib/utils';

export const GAME_MODES = ['survival', 'creative', 'adventure', 'spectator'] as const;
export type GameMode = (typeof GAME_MODES)[number];

export const GAME_MODE_LABELS: Record<GameMode, string> = {
	survival: 'Survival',
	creative: 'Creative',
	adventure: 'Adventure',
	spectator: 'Spectator',
};

export const isGameMode = (value: string | undefined): value is GameMode =>
	GAME_MODES.includes(value as GameMode);

/** Chat messages longer than this are cut (the client's chat limit). */
export const BROADCAST_MAX_LENGTH = 256;

const KEEP_INVENTORY_RULES = new Set(['keepInventory', 'keep_inventory']);

/**
 * True when `version` is `minVersion` or newer, compared on the Minecraft
 * version in it ("Paper 1.20.4" reads as 1.20.4). An unknown version passes:
 * every version mserve can download is recent. Year-based versions (26.1, …)
 * are newer than every 1.x.
 */
export const meetsMinVersion = (version: string | null | undefined, minVersion: string): boolean => {
	const primary = version ? getPrimaryMinecraftVersion(version) : null;
	if (!primary) return true;
	const have = primary.split('.').map(Number);
	const need = minVersion.split('.').map(Number);
	for (let index = 0; index < Math.max(have.length, need.length); index += 1) {
		const diff = (have[index] ?? 0) - (need[index] ?? 0);
		if (diff !== 0) return diff > 0;
	}
	return true;
};

/** The first version with the 1.13 command syntax (`execute at`, `effect give`). */
export const MODERN_COMMANDS_VERSION = '1.13';

/** A command aimed at one player, or `null` for an unsafe name. */
const forPlayer = (player: string | undefined, build: (name: string) => string): string | null =>
	player !== undefined && isValidPlayerName(player) ? build(player) : null;

export const buildOpCommand = (player: string | undefined) => forPlayer(player, (name) => `op ${name}`);
export const buildDeopCommand = (player: string | undefined) => forPlayer(player, (name) => `deop ${name}`);
export const buildKickCommand = (player: string | undefined) => forPlayer(player, (name) => `kick ${name}`);
export const buildBanCommand = (player: string | undefined) => forPlayer(player, (name) => `ban ${name}`);
export const buildPardonCommand = (player: string | undefined) => forPlayer(player, (name) => `pardon ${name}`);
export const buildToyboxWhitelistAddCommand = (player: string | undefined) =>
	player === undefined ? null : buildWhitelistAddCommand(player);
export const buildLightningCommand = (player: string | undefined) =>
	forPlayer(player, (name) => `execute at ${name} run summon lightning_bolt`);
export const buildHealCommand = (player: string | undefined) =>
	forPlayer(player, (name) => `effect give ${name} instant_health 1 10`);
export const buildGameModeCommand = (player: string | undefined, mode: string | undefined): string | null =>
	isGameMode(mode) ? forPlayer(player, (name) => `gamemode ${mode} ${name}`) : null;

/**
 * Broadcast text made safe for one `say` command: line breaks and other
 * control characters become spaces (a newline would end the command and start
 * another), whitespace collapses, and the result is capped at the chat limit.
 */
export const sanitizeBroadcastText = (text: string): string =>
	text
		.replace(/[\u0000-\u001f\u007f]+/g, ' ')
		.replace(/\s+/g, ' ')
		.trim()
		.slice(0, BROADCAST_MAX_LENGTH)
		.trim();

/** The `say` command for a broadcast, or `null` when nothing is left to send. */
export const buildBroadcastCommand = (text: string | undefined): string | null => {
	const clean = sanitizeBroadcastText(text ?? '');
	return clean ? `say ${clean}` : null;
};

/** The `gamerule` command that sets keep inventory, or `null` for an unknown rule name. */
export const buildKeepInventoryCommand = (rule: string | null | undefined, value: boolean): string | null =>
	rule && KEEP_INVENTORY_RULES.has(rule) ? `gamerule ${rule} ${value}` : null;
