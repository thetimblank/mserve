/**
 * The Toybox action registry: every action the Toybox tab and the Overview
 * panels offer, in one list. The UI renders straight from it (cards in the
 * Toybox, the World panel and the per-player menu on the Overview), so adding
 * an action is one entry here.
 *
 * - A **section** groups actions in the Toybox's left pane. A section that
 *   hasn't landed yet is `hidden`; the unit that fills it drops the flag. A
 *   section with `editors` also (or only) holds editors for saved Toybox data
 *   (announcements, timers and schedules) instead of registry actions.
 * - An **action id** is stable: pins in `.mserve-toybox.json` store it, so
 *   never rename one (moving it to another section is fine).
 * - `needsPlayer` actions act on one online player. On the Overview they sit
 *   in each player's menu; the rest sit in the Toybox - World panel.
 */
import {
	Ban,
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
	MessageSquareText,
	PanelBottom,
	Presentation,
	Navigation,
	Shield,
	Sparkles,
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
	ACTIONBAR_VERSION,
	MODERN_COMMANDS_VERSION,
	STATUS_EFFECTS,
	TEXT_COLORS,
	TITLE_VERSION,
	XP_AMOUNT_RULE,
	XP_UNITS,
	buildActionbarCommand,
	buildBanCommand,
	buildBroadcastCommand,
	buildColoredMessageCommand,
	buildTitleCommands,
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
	type TextColor,
} from './commands';
import { FUN_ACTIONS, FUN_PLAYER_ACTIONS } from './fun-actions';
import { GAME_RULE_ACTIONS, WORLD_ACTIONS } from './world-actions';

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
	/** Holds editors for saved Toybox data (announcements, timers, schedules, custom buttons), besides any actions. */
	editors?: boolean;
};

export const TOYBOX_GROUPS: readonly ToyboxGroup[] = [
	{ id: 'world', title: 'World' },
	{ id: 'players', title: 'Players' },
	{ id: 'events', title: 'Events' },
	{ id: 'yours', title: 'Yours' },
];

export const TOYBOX_SECTIONS: readonly ToyboxSection[] = [
	{ id: 'world', group: 'world', title: 'World', description: 'Time, weather, difficulty and the world border.' },
	{ id: 'game-rules', group: 'world', title: 'Game rules', description: 'Rules that change how the game plays.' },
	{ id: 'players', group: 'players', title: 'Players', description: 'Pick an online player and act on them.' },
	{ id: 'everyone', group: 'players', title: 'Everyone', description: 'Act on every online player at once.' },
	{
		id: 'messages',
		group: 'events',
		title: 'Messages',
		description: 'Talk to everyone on the server, now or on repeat.',
		editors: true,
	},
	{
		id: 'timers',
		group: 'events',
		title: 'Timers & schedules',
		description: 'Countdowns and actions that run on a schedule.',
		editors: true,
	},
	{ id: 'fun', group: 'events', title: 'Fun', description: 'Fireworks, lightning storms and other surprises.' },
	{
		id: 'custom-buttons',
		group: 'yours',
		title: 'Custom buttons',
		description: 'Your own buttons that run commands.',
		editors: true,
	},
];

/** A game rule's value, as `get_gamerules` reads it. */
export type GameruleReading = {
	/** The name the server understood (`keepInventory` before 1.21.11, `keep_inventory` after). */
	rule: string;
	value: boolean | number;
};

/** What actions read from the running server. */
export type ToyboxLiveState = {
	/** The server's Minecraft version, for builders whose syntax changed; `null` when unknown. */
	version: string | null;
	/**
	 * Game rules by the name the actions ask for (`get_gamerules`). A rule the
	 * server didn't answer (or that wasn't read yet) is missing.
	 */
	gamerules: Readonly<Record<string, GameruleReading>>;
};

export const EMPTY_TOYBOX_LIVE_STATE: ToyboxLiveState = { version: null, gamerules: {} };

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
			/** The range, and whether it is whole numbers; `parseToyboxNumber` checks a value against it. */
			rule: NumberRule;
			/** The text the field starts with; unset leaves it blank. */
			defaultValue?: string;
			/** A blank field is allowed: the builder gives it a meaning (the game decides). */
			optional?: boolean;
			/** For a blank field (what an empty value means). */
			placeholder?: string;
			/** Shown after the field (`min`, `blocks`). */
			unit?: string;
			/** Adds a slider with this step next to the field. */
			sliderStep?: number;
			/** One-click values: each runs the action with it at once. */
			presets?: readonly { label: string; value: number }[];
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
	/** The names of everyone online, when the list was read (a custom button run for each player). */
	players?: readonly string[] | null;
};

type ToyboxActionBase = {
	/** Stable: stored in the pins. */
	id: string;
	section: ToyboxSectionId;
	/** The card title, and the name in pin labels. */
	label: string;
	/** One line on the card, only when it says more than the title does. */
	description?: string;
	/** More words the Toybox's search finds the action's section by. */
	keywords?: readonly string[];
	icon: LucideIcon;
	/** Acts on one online player (the Players section, the Overview's player menus). */
	needsPlayer: boolean;
	/** Acts on everyone online (`@a`): disabled while no one is. */
	needsPlayersOnline?: boolean;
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
	/** A swatch shown with the action (a custom button's color). */
	color?: TextColor;
	/** The run button's text (the menu item on the Overview); defaults to `label`. */
	runLabel?: (context: ToyboxRunContext) => string;
	/** Why the action doesn't apply to this player (hidden in menus, disabled on cards), else `null`. */
	unavailableFor?: (player: OnlinePlayer) => string | null;
};

/** Runs console commands built from the context: one, or several in order (a title and its subtitle). */
export type ToyboxCommandAction = ToyboxActionBase & {
	kind: 'command';
	inputs: readonly ToyboxInput[];
	/** `null` when the inputs can't make a safe command. */
	build: (context: ToyboxRunContext) => string | readonly string[] | null;
	/** The toast once it was sent. */
	describe: (context: ToyboxRunContext) => string;
	/**
	 * For a command without inputs that turns something about the player on and
	 * off (Operator): the player field it reflects. Its card is a switch, and
	 * `build` flips the value it is given.
	 */
	switchFlag?: 'isOp';
};

/** An on/off value read live from the server (a game rule). */
export type ToyboxToggleAction = ToyboxActionBase & {
	kind: 'toggle';
	/** The game rules `read` looks at, by the name `get_gamerules` is asked for. */
	gamerules: readonly string[];
	/** The current value, `null` while unknown. */
	read: (live: ToyboxLiveState) => boolean | null;
	build: (value: boolean, live: ToyboxLiveState) => string | null;
	describe: (value: boolean) => string;
};

/** A whole number read live from the server (a game rule), with a field to change it. */
export type ToyboxNumberAction = ToyboxActionBase & {
	kind: 'number';
	/** The game rules `read` looks at, by the name `get_gamerules` is asked for. */
	gamerules: readonly string[];
	/** The range the field takes (whole numbers). */
	rule: NumberRule;
	/** Shown after the field (`%`, `blocks`). */
	unit?: string;
	/** The current value, `null` while unknown. */
	read: (live: ToyboxLiveState) => number | null;
	build: (value: number, live: ToyboxLiveState) => string | null;
	describe: (value: number) => string;
};

/**
 * Bans a player's IP address through `ban_player_ip`, which also notes who the
 * ban was for (`.mserve-ip-bans.json`), instead of a plain console command.
 */
export type ToyboxBanIpAction = ToyboxActionBase & { kind: 'ban-ip' };

export type ToyboxAction = ToyboxCommandAction | ToyboxToggleAction | ToyboxNumberAction | ToyboxBanIpAction;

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

const colorInput: ToyboxInput = { kind: 'choice', id: 'color', label: 'Color', options: TEXT_COLORS };

const UNBAN_HINT = 'Banned players are listed in the Overview players panel with an Unban button.';

export const TOYBOX_ACTIONS: readonly ToyboxAction[] = [
	// World and Game rules (`./world-actions.ts`)
	...WORLD_ACTIONS,
	...GAME_RULE_ACTIONS,

	// Messages
	{
		id: 'broadcast',
		section: 'messages',
		kind: 'command',
		label: 'Broadcast',
		description: 'Shows in chat with the [Server] tag.',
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
	{
		id: 'message-color',
		section: 'messages',
		kind: 'command',
		label: 'Message in color',
		description: 'A chat message without the [Server] tag.',
		icon: MessageSquareText,
		needsPlayer: false,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{ kind: 'text', id: 'message', label: 'Message', placeholder: 'Message everyone', maxLength: BROADCAST_MAX_LENGTH },
			colorInput,
		],
		runLabel: () => 'Send',
		build: (context) => buildColoredMessageCommand(context.values.message, context.values.color),
		describe: () => 'Message sent to everyone.',
	},
	{
		id: 'title',
		section: 'messages',
		kind: 'command',
		label: 'Title',
		description: "Big text across everyone's screen.",
		icon: Presentation,
		needsPlayer: false,
		minVersion: TITLE_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{ kind: 'text', id: 'title', label: 'Title', placeholder: 'Welcome!', maxLength: BROADCAST_MAX_LENGTH },
			{ kind: 'text', id: 'subtitle', label: 'Subtitle', placeholder: 'Optional', maxLength: BROADCAST_MAX_LENGTH },
			colorInput,
		],
		runLabel: () => 'Show',
		build: (context) => buildTitleCommands(context.values.title, context.values.subtitle, context.values.color),
		describe: () => 'Title shown to everyone.',
	},
	{
		id: 'actionbar',
		section: 'messages',
		kind: 'command',
		label: 'Action bar',
		description: "A short line above everyone's hotbar for a few seconds.",
		icon: PanelBottom,
		needsPlayer: false,
		minVersion: ACTIONBAR_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{ kind: 'text', id: 'message', label: 'Text', placeholder: 'Event starts soon', maxLength: BROADCAST_MAX_LENGTH },
			colorInput,
		],
		runLabel: () => 'Show',
		build: (context) => buildActionbarCommand(context.values.message, context.values.color),
		describe: () => "Shown above everyone's hotbar.",
	},

	// Players
	{
		id: 'operator',
		section: 'players',
		kind: 'command',
		label: 'Operator',
		description: 'Operators can use every command.',
		icon: Shield,
		needsPlayer: true,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		runLabel: (context) => (context.player?.isOp ? 'Remove operator' : 'Make operator'),
		switchFlag: 'isOp',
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
		description: 'Lets them join while the whitelist is on.',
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
		keywords: ['health'],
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
		keywords: ['hunger', 'saturation'],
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
		icon: Navigation,
		needsPlayer: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [{ kind: 'player', id: 'target', label: 'Teleport to' }],
		runLabel: () => 'Move',
		build: (context) => buildTeleportToPlayerCommand(playerName(context), context.values.target),
		describe: (context) => `Teleported ${playerName(context)} to ${context.values.target}.`,
	},
	{
		id: 'teleport-to-coords',
		section: 'players',
		kind: 'command',
		label: 'Teleport to coordinates',
		description: 'Stays in the world they are in.',
		icon: MapPin,
		needsPlayer: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			number('x', 'X', '0', COORDINATE_RULE),
			number('y', 'Y', '100', HEIGHT_RULE),
			number('z', 'Z', '0', COORDINATE_RULE),
		],
		runLabel: () => 'Move',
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
		keywords: ['inventory'],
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
		runLabel: () => 'Add',
		build: (context) => buildGiveCommand(playerName(context), context.values.item, context.values.count),
		describe: (context) =>
			`Gave ${playerName(context)} ${context.values.count} ${context.values.item?.trim().toLowerCase()}.`,
	},
	{
		id: 'give-xp',
		section: 'players',
		kind: 'command',
		label: 'Give experience',
		keywords: ['points', 'levels'],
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
		runLabel: () => 'Add',
		build: (context) => buildExperienceCommand(playerName(context), context.values.amount, context.values.unit),
		describe: (context) =>
			`Gave ${playerName(context)} ${context.values.amount} experience ${context.values.unit}.`,
	},
	{
		id: 'apply-effect',
		section: 'players',
		kind: 'command',
		label: 'Apply an effect',
		keywords: ['potion'],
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
		runLabel: () => 'Add',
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
		icon: Zap,
		needsPlayer: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: (context) => buildLightningCommand(playerName(context)),
		describe: (context) => `Struck ${playerName(context)} with lightning.`,
	},
	...FUN_PLAYER_ACTIONS,
	{
		id: 'kick',
		section: 'players',
		kind: 'command',
		label: 'Kick',
		description: 'They can join again.',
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
		description: 'Armor and offhand included.',
		keywords: ['items'],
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
		description: 'Keeps them out until you unban them.',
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
		description: 'No one can join from their address.',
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
		keywords: ['health'],
		icon: Heart,
		needsPlayer: false,
		needsPlayersOnline: true,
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
		keywords: ['hunger', 'saturation'],
		icon: Drumstick,
		needsPlayer: false,
		needsPlayersOnline: true,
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
		icon: Gamepad2,
		needsPlayer: false,
		needsPlayersOnline: true,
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
		icon: UsersRound,
		needsPlayer: false,
		needsPlayersOnline: true,
		pinnable: false,
		defaultPinned: false,
		inputs: [{ kind: 'player', id: 'target', label: 'Teleport everyone to' }],
		runLabel: () => 'Move',
		build: (context) => buildTeleportAllCommand(context.values.target),
		describe: (context) => `Teleported everyone to ${context.values.target}.`,
	},
	{
		id: 'clear-effects-all',
		section: 'everyone',
		kind: 'command',
		label: "Clear everyone's effects",
		keywords: ['potion'],
		icon: Eraser,
		needsPlayer: false,
		needsPlayersOnline: true,
		minVersion: MODERN_COMMANDS_VERSION,
		pinnable: true,
		defaultPinned: false,
		inputs: [],
		build: () => buildClearEffectsAllCommand(),
		describe: () => "Cleared everyone's effects.",
	},

	// Fun (`./fun-actions.ts`)
	...FUN_ACTIONS,
];

const ACTIONS_BY_ID = new Map(TOYBOX_ACTIONS.map((action) => [action.id, action]));

export const getToyboxAction = (id: string): ToyboxAction | undefined => ACTIONS_BY_ID.get(id);

/** The sections the Toybox lists, in display order. */
export const getVisibleToyboxSections = (): ToyboxSection[] =>
	TOYBOX_SECTIONS.filter((section) => !section.hidden);

export const getToyboxSectionActions = (section: ToyboxSectionId): ToyboxAction[] =>
	TOYBOX_ACTIONS.filter((action) => action.section === section);

/**
 * True when the action takes a form: several inputs, or one that is not a
 * single text field (Broadcast) or a single choice (game mode), such as
 * coordinates, a number or a second player. The form is on its Toybox card
 * only: the Overview has room for a button, a menu of choices or one text
 * field, so these actions aren't pinnable.
 */
export const isToyboxFormAction = (action: ToyboxAction): boolean => {
	if (action.kind !== 'command' || action.inputs.length === 0) return false;
	const [only] = action.inputs;
	return action.inputs.length > 1 || (only.kind !== 'text' && only.kind !== 'choice');
};

/** True when the action's Toybox card is itself the control: a switch, or a click that runs it. */
export const isToyboxCardControl = (action: ToyboxAction): boolean =>
	action.kind === 'toggle' || action.kind === 'ban-ip' || (action.kind === 'command' && action.inputs.length === 0);

/**
 * A section's cards in two groups, so a row holds cards of a similar height:
 * the ones that are the control (destructive ones last), then the ones with
 * inputs or choices. Each group starts its own row, and keeps the registry
 * order otherwise. The Overview keeps the pin order.
 */
export const groupToyboxCards = (actions: readonly ToyboxAction[]): ToyboxAction[][] => {
	const controls = actions.filter(isToyboxCardControl);
	return [
		[...controls.filter((action) => !action.destructive), ...controls.filter((action) => action.destructive)],
		actions.filter((action) => !isToyboxCardControl(action)),
	].filter((group) => group.length > 0);
};

/** The game rules these actions read, each once, to ask `get_gamerules` for. */
export const getToyboxGamerules = (actions: readonly ToyboxAction[]): string[] => [
	...new Set(
		actions.flatMap((action) => (action.kind === 'toggle' || action.kind === 'number' ? action.gamerules : [])),
	),
];

/** False when the server's Minecraft version is older than the action's `minVersion`. */
export const isToyboxActionSupported = (action: ToyboxAction, version: string | null | undefined): boolean =>
	!action.minVersion || meetsMinVersion(version, action.minVersion);

/** The run button's text. */
export const resolveToyboxRunLabel = (action: ToyboxAction, context: ToyboxRunContext): string =>
	action.runLabel?.(context) ?? action.label;

/** The `#hash` URL of a Toybox section. */
export const getToyboxSectionUrl = (serverId: string, section: ToyboxSectionId) =>
	`/servers/${encodeURIComponent(serverId)}/toybox#${section}`;
