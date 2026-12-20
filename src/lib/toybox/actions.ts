/**
 * The Toybox action registry: every action the Toybox tab and the Overview
 * panels offer, in one list. The UI renders straight from it (cards in the
 * Toybox, the World panel and the per-player menu on the Overview), so adding
 * an action is one entry here.
 *
 * - A **section** groups actions in the Toybox's left pane. A section that
 *   hasn't landed yet is `hidden`; the unit that fills it drops the flag.
 * - An **action id** is stable: pins in `.mserve-toybox.json` store it, so
 *   never rename one (moving it to another section is fine).
 * - `needsPlayer` actions act on one online player. On the Overview they sit
 *   in each player's menu; the rest sit in the Toybox - World panel.
 */
import {
	Ban,
	CloudSun,
	Drumstick,
	Eraser,
	FlaskConical,
	Gamepad2,
	Gift,
	Globe,
	Heart,
	LogOut,
	Megaphone,
	MapPin,
	Moon,
	Navigation,
	PackageCheck,
	Save,
	Shield,
	Sparkles,
	Sun,
	Trash2,
	UserPlus,
	UsersRound,
	Zap,
	type LucideIcon,
} from 'lucide-react';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	BROADCAST_MAX_LENGTH,
	COORDINATE_RULE,
	EFFECT_AMPLIFIER_RULE,
	EFFECT_SECONDS_RULE,
	GAME_MODES,
	GAME_MODE_LABELS,
	GIVE_COUNT_RULE,
	GIVE_ITEM_SUGGESTIONS,
	HEIGHT_RULE,
	MODERN_COMMANDS_VERSION,
	STATUS_EFFECTS,
	XP_AMOUNT_RULE,
	XP_UNITS,
	buildBanCommand,
	buildBroadcastCommand,
	buildClearEffectsAllCommand,
	buildClearInventoryCommand,
	buildDeopCommand,
	buildEffectGiveCommand,
	buildExperienceCommand,
	buildFeedAllCommand,
	buildFeedCommand,
	buildGameModeAllCommand,
	buildGameModeCommand,
	buildGiveCommand,
	buildHealAllCommand,
	buildHealCommand,
	buildKeepInventoryCommand,
	buildKickCommand,
	buildLightningCommand,
	buildOpCommand,
	buildTeleportAllCommand,
	buildTeleportToCoordsCommand,
	buildTeleportToPlayerCommand,
	buildToyboxWhitelistAddCommand,
	isGameMode,
	meetsMinVersion,
	type ItemSuggestion,
	type NumberRule,
} from './commands';

export type ToyboxGroupId = 'world' | 'players' | 'events' | 'yours';

export type ToyboxSectionId =
	| 'world'
	| 'game-rules'
	| 'players'
	| 'everyone'
	| 'messages'
	| 'timers'
	| 'fun'
	| 'custom-buttons';

export type ToyboxGroup = { id: ToyboxGroupId; title: string };

export type ToyboxSection = {
	/** Also the `#hash` that deep-links to it. */
	id: ToyboxSectionId;
	group: ToyboxGroupId;
	title: string;
	description: string;
	/** Not built yet: left out of the Toybox until its unit lands. */
	hidden?: boolean;
};

export const TOYBOX_GROUPS: readonly ToyboxGroup[] = [
	{ id: 'world', title: 'World' },
	{ id: 'players', title: 'Players' },
	{ id: 'events', title: 'Events' },
	{ id: 'yours', title: 'Yours' },
];

export const TOYBOX_SECTIONS: readonly ToyboxSection[] = [
	{ id: 'world', group: 'world', title: 'World', description: 'Time, weather and saving the world.' },
	{ id: 'game-rules', group: 'world', title: 'Game rules', description: 'Rules that change how the game plays.' },
	{ id: 'players', group: 'players', title: 'Players', description: 'Pick an online player and act on them.' },
	{ id: 'everyone', group: 'players', title: 'Everyone', description: 'Act on every online player at once.' },
	{ id: 'messages', group: 'events', title: 'Messages', description: 'Talk to everyone on the server.' },
	{ id: 'timers', group: 'events', title: 'Timers & schedules', description: 'Countdowns and actions that run on a schedule.', hidden: true },
	{ id: 'fun', group: 'events', title: 'Fun', description: 'Fireworks, lightning storms and other surprises.', hidden: true },
	{ id: 'custom-buttons', group: 'yours', title: 'Custom buttons', description: 'Your own buttons that run commands.', hidden: true },
];

/** What actions read from the running server (`get_online_players` today). */
export type ToyboxLiveState = {
	/** `null` when the server didn't answer the game rule query. */
	keepInventory: boolean | null;
	/** The rule name the server understood (`keepInventory` before 1.21.11). */
	keepInventoryRule: string | null;
};

export const EMPTY_TOYBOX_LIVE_STATE: ToyboxLiveState = { keepInventory: null, keepInventoryRule: null };

/** A value the user gives before an action runs. */
export type ToyboxInput =
	| {
			kind: 'text';
			id: string;
			label: string;
			placeholder: string;
			maxLength: number;
			/** Suggested values (offered by version); any other value can still be typed. */
			suggestions?: readonly ItemSuggestion[];
	  }
	| { kind: 'choice'; id: string; label: string; options: readonly { value: string; label: string }[] }
	| {
			kind: 'number';
			id: string;
			label: string;
			/** The text the field starts with. */
			defaultValue: string;
			rule: NumberRule;
	  }
	/** One of the online players, other than the target of the action. */
	| { kind: 'player'; id: string; label: string };

/** Everything an action's builders see. */
export type ToyboxRunContext = {
	/** The target of a `needsPlayer` action, else `null`. */
	player: OnlinePlayer | null;
	/** Input values by input id. */
	values: Readonly<Record<string, string>>;
	live: ToyboxLiveState;
};

type ToyboxActionBase = {
	/** Stable: stored in the pins. */
	id: string;
	section: ToyboxSectionId;
	/** The card title, and the name in pin labels. */
	label: string;
	/** One line on the card. */
	description: string;
	icon: LucideIcon;
	/** Acts on one online player (the Players section, the Overview's player menus). */
	needsPlayer: boolean;
	/** The oldest Minecraft version the command works on; unset for every version. */
	minVersion?: string;
	/** Asks first (a dialog with this text) before it runs. */
	confirm?: {
		title: (context: ToyboxRunContext) => string;
		description: string;
		confirmLabel: string;
	};
	/** Can be pinned to the Overview. */
	pinnable: boolean;
	/** Pinned on a server whose pins were never changed. */
	defaultPinned: boolean;
	/** Red, for actions that are hard to undo. */
	destructive?: boolean;
	/** The run button's text (the menu item on the Overview); defaults to `label`. */
	runLabel?: (context: ToyboxRunContext) => string;
	/** Why the action doesn't apply to this player (hidden in menus, disabled on cards), else `null`. */
	unavailableFor?: (player: OnlinePlayer) => string | null;
};

/** Runs one console command built from the context. */
export type ToyboxCommandAction = ToyboxActionBase & {
	kind: 'command';
	inputs: readonly ToyboxInput[];
	/** `null` when the inputs can't make a safe command. */
	build: (context: ToyboxRunContext) => string | null;
	/** The toast once it was sent. */
	describe: (context: ToyboxRunContext) => string;
};

/** An on/off value read live from the server (a game rule). */
export type ToyboxToggleAction = ToyboxActionBase & {
	kind: 'toggle';
	/** The current value, `null` while unknown. */
	read: (live: ToyboxLiveState) => boolean | null;
	build: (value: boolean, live: ToyboxLiveState) => string | null;
	describe: (value: boolean) => string;
};

/**
 * Bans a player's IP address through `ban_player_ip`, which also notes who the
 * ban was for (`.mserve-ip-bans.json`), instead of a plain console command.
 */
export type ToyboxBanIpAction = ToyboxActionBase & { kind: 'ban-ip' };

export type ToyboxAction = ToyboxCommandAction | ToyboxToggleAction | ToyboxBanIpAction;

const playerName = (context: ToyboxRunContext) => context.player?.name;

const number = (id: string, label: string, defaultValue: string, rule: NumberRule): ToyboxInput => ({
	kind: 'number',
	id,
	label,
	defaultValue,
	rule,
});

const gameModeInput: ToyboxInput = {
	kind: 'choice',
	id: 'mode',
	label: 'Game mode',
	options: GAME_MODES.map((mode) => ({ value: mode, label: GAME_MODE_LABELS[mode] })),
};

const describeGameMode = (mode: string | undefined) => (isGameMode(mode) ? GAME_MODE_LABELS[mode] : mode);

const UNBAN_HINT = 'Banned players are listed in the Overview players panel with an Unban button.';

export const TOYBOX_ACTIONS: readonly ToyboxAction[] = [
	// World
	{
		id: 'time-day',
		section: 'world',
		kind: 'command',
		label: 'Day',
		description: 'Sets the time to morning.',
		icon: Sun,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'time set day',
		describe: () => 'It is now day.',
	},
	{
		id: 'time-night',
		section: 'world',
		kind: 'command',
		label: 'Night',
		description: 'Sets the time to nightfall.',
		icon: Moon,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'time set night',
		describe: () => 'It is now night.',
	},
	{
		id: 'weather-clear',
		section: 'world',
		kind: 'command',
		label: 'Clear weather',
		description: 'Stops rain and thunder.',
		icon: CloudSun,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'weather clear',
		describe: () => 'The weather is clear.',
	},
	{
		id: 'save-world',
		section: 'world',
		kind: 'command',
		label: 'Save world',
		description: 'Writes the world to disk now.',
		icon: Save,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'save-all',
		describe: () => 'World saved.',
	},

	// Game rules
	{
		id: 'keep-inventory',
		section: 'game-rules',
		kind: 'toggle',
		label: 'Keep items after dying',
		description: 'Players keep their items and experience when they die.',
		icon: PackageCheck,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		read: (live) => (live.keepInventoryRule ? live.keepInventory : null),
		build: (value, live) => buildKeepInventoryCommand(live.keepInventoryRule, value),
		describe: (value) =>
			value ? 'Players keep their items when they die.' : 'Players drop their items when they die.',
	},

	// Messages
	{
		id: 'broadcast',
		section: 'messages',
		kind: 'command',
		label: 'Broadcast',
		description: 'Sends a chat message to everyone online.',
		icon: Megaphone,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: true,
		inputs: [
			{
				kind: 'text',
				id: 'message',
				label: 'Message to broadcast',
				placeholder: 'Message everyone',
				maxLength: BROADCAST_MAX_LENGTH,
			},
		],
		runLabel: () => 'Send',
		build: (context) => buildBroadcastCommand(context.values.message),
		describe: () => 'Message sent to everyone.',
	},

	// Players
	{
		id: 'operator',
		section: 'players',
		kind: 'command',
		label: 'Operator',
		description: 'Gives or takes away operator powers (all commands).',
		icon: Shield,
		needsPlayer: true,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		runLabel: (context) => (context.player?.isOp ? 'Remove operator' : 'Make operator'),
		build: (context) =>
			context.player?.isOp ? buildDeopCommand(playerName(context)) : buildOpCommand(playerName(context)),
		describe: (context) =>
			context.player?.isOp
				? `${playerName(context)} is no longer an operator.`
				: `${playerName(context)} is now an operator.`,
	},
	{
		id: 'whitelist-add',
		section: 'players',
		kind: 'command',
		label: 'Add to whitelist',
		description: 'Lets the player join while the whitelist is on.',
		icon: UserPlus,
		needsPlayer: true,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		unavailableFor: (player) => (player.isWhitelisted ? 'Already on the whitelist.' : null),
		build: (context) => buildToyboxWhitelistAddCommand(playerName(context)),
		describe: (context) => `Added ${playerName(context)} to the whitelist.`,
	},
	{
		id: 'game-mode',
		section: 'players',
		kind: 'command',
		label: 'Game mode',
		description: 'Switches the player to another game mode.',
		icon: Gamepad2,
		needsPlayer: true,
		pinnable: true,
		defaultPinned: true,
		inputs: [gameModeInput],
		build: (context) => buildGameModeCommand(playerName(context), context.values.mode),
		describe: (context) => `${playerName(context)} is now in ${describeGameMode(context.values.mode)} mode.`,
	},
	{
		id: 'heal',
		section: 'players',
		kind: 'command',
		label: 'Heal',
		description: "Fills the player's health.",
		icon: Heart,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: (context) => buildHealCommand(playerName(context)),
		describe: (context) => `Healed ${playerName(context)}.`,
	},
	{
		id: 'feed',
		section: 'players',
		kind: 'command',
		label: 'Feed',
		description: "Fills the player's hunger and saturation.",
		icon: Drumstick,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: false,
		inputs: [],
		build: (context) => buildFeedCommand(playerName(context)),
		describe: (context) => `Fed ${playerName(context)}.`,
	},
	{
		id: 'teleport-to-player',
		section: 'players',
		kind: 'command',
		label: 'Teleport to a player',
		description: 'Moves the player to another player.',
		icon: Navigation,
		needsPlayer: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [{ kind: 'player', id: 'target', label: 'Teleport to' }],
		runLabel: () => 'Teleport',
		build: (context) => buildTeleportToPlayerCommand(playerName(context), context.values.target),
		describe: (context) => `Teleported ${playerName(context)} to ${context.values.target}.`,
	},
	{
		id: 'teleport-to-coords',
		section: 'players',
		kind: 'command',
		label: 'Teleport to coordinates',
		description: 'Moves the player to a spot in the world they are in.',
		icon: MapPin,
		needsPlayer: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			number('x', 'X', '0', COORDINATE_RULE),
			number('y', 'Y', '100', HEIGHT_RULE),
			number('z', 'Z', '0', COORDINATE_RULE),
		],
		runLabel: () => 'Teleport',
		build: (context) =>
			buildTeleportToCoordsCommand(playerName(context), context.values.x, context.values.y, context.values.z),
		describe: (context) =>
			`Teleported ${playerName(context)} to ${context.values.x} ${context.values.y} ${context.values.z}.`,
	},
	{
		id: 'give-item',
		section: 'players',
		kind: 'command',
		label: 'Give an item',
		description: 'Puts an item in their inventory.',
		icon: Gift,
		needsPlayer: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'text',
				id: 'item',
				label: 'Item id',
				placeholder: 'diamond',
				maxLength: 100,
				suggestions: GIVE_ITEM_SUGGESTIONS,
			},
			number('count', 'Count', '1', GIVE_COUNT_RULE),
		],
		runLabel: () => 'Give',
		build: (context) => buildGiveCommand(playerName(context), context.values.item, context.values.count),
		describe: (context) =>
			`Gave ${playerName(context)} ${context.values.count} ${context.values.item?.trim().toLowerCase()}.`,
	},
	{
		id: 'give-xp',
		section: 'players',
		kind: 'command',
		label: 'Give experience',
		description: 'Adds experience points or whole levels.',
		icon: Sparkles,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			number('amount', 'Amount', '10', XP_AMOUNT_RULE),
			{
				kind: 'choice',
				id: 'unit',
				label: 'Unit',
				options: XP_UNITS.map((unit) => ({ value: unit, label: unit === 'points' ? 'Points' : 'Levels' })),
			},
		],
		runLabel: () => 'Give',
		build: (context) => buildExperienceCommand(playerName(context), context.values.amount, context.values.unit),
		describe: (context) =>
			`Gave ${playerName(context)} ${context.values.amount} experience ${context.values.unit}.`,
	},
	{
		id: 'apply-effect',
		section: 'players',
		kind: 'command',
		label: 'Apply an effect',
		description: 'Gives a potion effect for some seconds.',
		icon: FlaskConical,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{ kind: 'choice', id: 'effect', label: 'Effect', options: STATUS_EFFECTS },
			number('seconds', 'Seconds', '30', EFFECT_SECONDS_RULE),
			number('amplifier', 'Strength (0 is level I)', '0', EFFECT_AMPLIFIER_RULE),
		],
		runLabel: () => 'Apply',
		build: (context) =>
			buildEffectGiveCommand(
				playerName(context),
				context.values.effect,
				context.values.seconds,
				context.values.amplifier,
			),
		describe: (context) => {
			const effect = STATUS_EFFECTS.find((entry) => entry.value === context.values.effect);
			return `Applied ${effect?.label ?? context.values.effect} to ${playerName(context)}.`;
		},
	},
	{
		id: 'lightning',
		section: 'players',
		kind: 'command',
		label: 'Strike with lightning',
		description: 'Summons a lightning bolt on the player.',
		icon: Zap,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: (context) => buildLightningCommand(playerName(context)),
		describe: (context) => `Struck ${playerName(context)} with lightning.`,
	},
	{
		id: 'kick',
		section: 'players',
		kind: 'command',
		label: 'Kick',
		description: 'Disconnects the player. They can join again.',
		icon: LogOut,
		needsPlayer: true,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: (context) => buildKickCommand(playerName(context)),
		describe: (context) => `Kicked ${playerName(context)}.`,
	},
	{
		id: 'clear-inventory',
		section: 'players',
		kind: 'command',
		label: 'Clear inventory',
		description: 'Removes every item the player carries.',
		icon: Trash2,
		needsPlayer: true,
		destructive: true,
		pinnable: true,
		defaultPinned: false,
		confirm: {
			title: (context) => `Clear ${playerName(context)}'s inventory?`,
			description: 'Every item they carry, wear and hold is deleted. This cannot be undone.',
			confirmLabel: 'Clear inventory',
		},
		inputs: [],
		build: (context) => buildClearInventoryCommand(playerName(context)),
		describe: (context) => `Cleared ${playerName(context)}'s inventory.`,
	},
	{
		id: 'ban',
		section: 'players',
		kind: 'command',
		label: 'Ban',
		description: 'Kicks the player and keeps them out until unbanned.',
		icon: Ban,
		needsPlayer: true,
		destructive: true,
		pinnable: true,
		defaultPinned: true,
		confirm: {
			title: (context) => `Ban ${playerName(context)}?`,
			description: `They are kicked and can't join again until you unban them. ${UNBAN_HINT}`,
			confirmLabel: 'Ban',
		},
		inputs: [],
		build: (context) => buildBanCommand(playerName(context)),
		describe: (context) => `Banned ${playerName(context)}.`,
	},
	{
		id: 'ban-ip',
		section: 'players',
		kind: 'ban-ip',
		label: 'Ban IP',
		description: "Bans the player's IP address, so no one can join from it.",
		icon: Globe,
		needsPlayer: true,
		destructive: true,
		pinnable: true,
		defaultPinned: true,
		confirm: {
			title: (context) => `Ban ${playerName(context)}'s IP address?`,
			description:
				'They are kicked, and no one can join from their IP address until you unban it. That includes other players who share it, such as people on the same home network. IP bans are listed in the Overview players panel with an Unban button.',
			confirmLabel: 'Ban IP',
		},
	},

	// Everyone
	{
		id: 'heal-all',
		section: 'everyone',
		kind: 'command',
		label: 'Heal everyone',
		description: "Fills every online player's health.",
		icon: Heart,
		needsPlayer: false,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: false,
		inputs: [],
		build: () => buildHealAllCommand(),
		describe: () => 'Healed everyone.',
	},
	{
		id: 'feed-all',
		section: 'everyone',
		kind: 'command',
		label: 'Feed everyone',
		description: "Fills every online player's hunger and saturation.",
		icon: Drumstick,
		needsPlayer: false,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: false,
		inputs: [],
		build: () => buildFeedAllCommand(),
		describe: () => 'Fed everyone.',
	},
	{
		id: 'game-mode-all',
		section: 'everyone',
		kind: 'command',
		label: 'Game mode for everyone',
		description: 'Switches every online player to one game mode.',
		icon: Gamepad2,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: false,
		inputs: [gameModeInput],
		build: (context) => buildGameModeAllCommand(context.values.mode),
		describe: (context) => `Everyone is now in ${describeGameMode(context.values.mode)} mode.`,
	},
	{
		id: 'teleport-all',
		section: 'everyone',
		kind: 'command',
		label: 'Teleport everyone to a player',
		description: 'Brings every other online player to one player.',
		icon: UsersRound,
		needsPlayer: false,
		pinnable: false,
		defaultPinned: false,
		inputs: [{ kind: 'player', id: 'target', label: 'Teleport everyone to' }],
		runLabel: () => 'Teleport everyone',
		build: (context) => buildTeleportAllCommand(context.values.target),
		describe: (context) => `Teleported everyone to ${context.values.target}.`,
	},
	{
		id: 'clear-effects-all',
		section: 'everyone',
		kind: 'command',
		label: "Clear everyone's effects",
		description: 'Removes every potion effect from every online player.',
		icon: Eraser,
		needsPlayer: false,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: false,
		inputs: [],
		build: () => buildClearEffectsAllCommand(),
		describe: () => "Cleared everyone's effects.",
	},
];

const ACTIONS_BY_ID = new Map(TOYBOX_ACTIONS.map((action) => [action.id, action]));

export const getToyboxAction = (id: string): ToyboxAction | undefined => ACTIONS_BY_ID.get(id);

/** The sections the Toybox lists, in display order. */
export const getVisibleToyboxSections = (): ToyboxSection[] =>
	TOYBOX_SECTIONS.filter((section) => !section.hidden);

export const getToyboxSectionActions = (section: ToyboxSectionId): ToyboxAction[] =>
	TOYBOX_ACTIONS.filter((action) => action.section === section);

/** False when the server's Minecraft version is older than the action's `minVersion`. */
export const isToyboxActionSupported = (action: ToyboxAction, version: string | null | undefined): boolean =>
	!action.minVersion || meetsMinVersion(version, action.minVersion);

/** The run button's text. */
export const resolveToyboxRunLabel = (action: ToyboxAction, context: ToyboxRunContext): string =>
	action.runLabel?.(context) ?? action.label;

/** The `#hash` URL of a Toybox section. */
export const getToyboxSectionUrl = (serverId: string, section: ToyboxSectionId) =>
	`/servers/${encodeURIComponent(serverId)}/toybox#${section}`;
