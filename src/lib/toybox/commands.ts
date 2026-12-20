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

/** A game rule name as the server spells it (`keepInventory`, `keep_inventory`). */
const GAMERULE_NAME = /^[A-Za-z0-9_]{1,64}$/;

/**
 * The `gamerule` command that sets `rule` (the name the server understood,
 * from `get_gamerules`), or `null` for an unsafe name or a number that isn't
 * a whole number.
 */
export const buildGameruleCommand = (rule: string | null | undefined, value: boolean | number): string | null => {
	if (!rule || !GAMERULE_NAME.test(rule)) return null;
	if (typeof value === 'number' && !Number.isSafeInteger(value)) return null;
	return `gamerule ${rule} ${value}`;
};

export type NumberRule = { min: number; max: number; integer: boolean };

/**
 * A number typed into a field: plain decimal digits only (no exponent, no
 * `~` relative values, no hex), inside `rule`. `null` for anything else, so
 * a value can never carry a second argument or command into the line.
 */
export const parseToyboxNumber = (value: string | undefined, rule: NumberRule): number | null => {
	const text = (value ?? '').trim();
	if (!(rule.integer ? /^-?\d{1,9}$/ : /^-?\d{1,9}(\.\d{1,3})?$/).test(text)) return null;
	const number = Number(text);
	if (!Number.isFinite(number) || number < rule.min || number > rule.max) return null;
	return number === 0 ? 0 : number;
};

/** Ticks in a Minecraft day; `time set` takes 0 up to this. */
export const DAY_TICKS = 24000;
export const TIME_TICKS_RULE: NumberRule = { min: 0, max: DAY_TICKS, integer: true };

export const buildTimeSetCommand = (ticks: string | undefined): string | null => {
	const value = parseToyboxNumber(ticks, TIME_TICKS_RULE);
	return value === null ? null : `time set ${value}`;
};

export const WEATHERS = ['clear', 'rain', 'thunder'] as const;
export type Weather = (typeof WEATHERS)[number];

export const WEATHER_LABELS: Record<Weather, string> = { clear: 'Clear', rain: 'Rain', thunder: 'Thunder' };

export const isWeather = (value: string | undefined): value is Weather => WEATHERS.includes(value as Weather);

/** A weather duration in minutes, up to a day. */
export const WEATHER_MINUTES_RULE: NumberRule = { min: 1, max: 1440, integer: true };

/** 1.19.4 made `/weather`'s duration a time (ticks unless it has a unit); before, a bare number was seconds. */
export const WEATHER_TIME_UNITS_VERSION = '1.19.4';

/**
 * The `weather` command. A blank duration leaves it to the game; a duration is
 * in minutes, sent as seconds in the syntax the server's version reads.
 */
export const buildWeatherCommand = (
	weather: string | undefined,
	minutes: string | undefined,
	version: string | null | undefined,
): string | null => {
	if (!isWeather(weather)) return null;
	if (!minutes?.trim()) return `weather ${weather}`;
	const value = parseToyboxNumber(minutes, WEATHER_MINUTES_RULE);
	if (value === null) return null;
	const seconds = value * 60;
	return `weather ${weather} ${meetsMinVersion(version, WEATHER_TIME_UNITS_VERSION) ? `${seconds}s` : seconds}`;
};

export const DIFFICULTIES = ['peaceful', 'easy', 'normal', 'hard'] as const;
export type Difficulty = (typeof DIFFICULTIES)[number];

export const DIFFICULTY_LABELS: Record<Difficulty, string> = {
	peaceful: 'Peaceful',
	easy: 'Easy',
	normal: 'Normal',
	hard: 'Hard',
};

export const buildDifficultyCommand = (difficulty: string | undefined): string | null =>
	DIFFICULTIES.includes(difficulty as Difficulty) ? `difficulty ${difficulty}` : null;

/** The widest world border the game takes, in blocks. */
export const WORLD_BORDER_SIZE_RULE: NumberRule = { min: 1, max: 59_999_968, integer: true };
/** How far from 0 the world border's center can be, on either axis. */
export const WORLD_BORDER_CENTER_RULE: NumberRule = { min: -29_999_984, max: 29_999_984, integer: true };
export const WORLD_BORDER_WARNING_RULE: NumberRule = { min: 0, max: 59_999_968, integer: true };

export const buildWorldBorderSizeCommand = (size: string | undefined): string | null => {
	const value = parseToyboxNumber(size, WORLD_BORDER_SIZE_RULE);
	return value === null ? null : `worldborder set ${value}`;
};

export const buildWorldBorderCenterCommand = (x: string | undefined, z: string | undefined): string | null => {
	const centerX = parseToyboxNumber(x, WORLD_BORDER_CENTER_RULE);
	const centerZ = parseToyboxNumber(z, WORLD_BORDER_CENTER_RULE);
	return centerX === null || centerZ === null ? null : `worldborder center ${centerX} ${centerZ}`;
};

export const buildWorldBorderWarningCommand = (blocks: string | undefined): string | null => {
	const value = parseToyboxNumber(blocks, WORLD_BORDER_WARNING_RULE);
	return value === null ? null : `worldborder warning distance ${value}`;
};

// ---- Players + Everyone ----

/** Teleport coordinates: the world border's reach sideways, a generous range up and down. */
export const COORDINATE_RULE: NumberRule = { min: -30_000_000, max: 30_000_000, integer: false };
export const HEIGHT_RULE: NumberRule = { min: -4096, max: 4096, integer: false };
/** Two stacks short of a full inventory is plenty; `give` itself allows 6400. */
export const GIVE_COUNT_RULE: NumberRule = { min: 1, max: 2304, integer: true };
export const XP_AMOUNT_RULE: NumberRule = { min: 1, max: 10_000, integer: true };
export const EFFECT_SECONDS_RULE: NumberRule = { min: 1, max: 1_000_000, integer: true };
export const EFFECT_AMPLIFIER_RULE: NumberRule = { min: 0, max: 255, integer: true };

/** An item id like `diamond` or `minecraft:diamond`: no components, NBT or spaces. */
const ITEM_ID_PATTERN = /^(?:[a-z0-9_.-]+:)?[a-z0-9_./-]+$/;
const ITEM_ID_MAX_LENGTH = 100;

/** The id in lower case, or `null` when it isn't a plain item id. */
export const normalizeItemId = (value: string | undefined): string | null => {
	const id = (value ?? '').trim().toLowerCase();
	return id && id.length <= ITEM_ID_MAX_LENGTH && ITEM_ID_PATTERN.test(id) ? id : null;
};

export type ItemSuggestion = { value: string; minVersion?: string };

/**
 * Common items for the item field. Only ids that kept their name through the
 * 1.13 "flattening" (`planks`, `log`, `wool` and `firework` were renamed), and
 * newer items carry the version they came in. Any other id can still be typed.
 */
export const GIVE_ITEM_SUGGESTIONS: readonly ItemSuggestion[] = [
	{ value: 'diamond' },
	{ value: 'emerald' },
	{ value: 'iron_ingot' },
	{ value: 'gold_ingot' },
	{ value: 'netherite_ingot', minVersion: '1.16' },
	{ value: 'diamond_sword' },
	{ value: 'diamond_pickaxe' },
	{ value: 'diamond_axe' },
	{ value: 'diamond_shovel' },
	{ value: 'bow' },
	{ value: 'arrow' },
	{ value: 'crossbow', minVersion: '1.14' },
	{ value: 'trident', minVersion: '1.13' },
	{ value: 'shield', minVersion: '1.9' },
	{ value: 'elytra', minVersion: '1.9' },
	{ value: 'totem_of_undying', minVersion: '1.11' },
	{ value: 'golden_apple' },
	{ value: 'cooked_beef' },
	{ value: 'bread' },
	{ value: 'torch' },
	{ value: 'tnt' },
	{ value: 'ender_pearl' },
	{ value: 'experience_bottle' },
	{ value: 'water_bucket' },
	{ value: 'lava_bucket' },
	{ value: 'shears' },
	{ value: 'saddle' },
	{ value: 'name_tag' },
	{ value: 'cobblestone' },
	{ value: 'obsidian' },
	{ value: 'ender_chest' },
	{ value: 'diamond_block' },
];

/** Effects offered by Apply effect (`effect give`, 1.13+ names). */
export const STATUS_EFFECTS: readonly { value: string; label: string }[] = [
	{ value: 'speed', label: 'Speed' },
	{ value: 'haste', label: 'Haste' },
	{ value: 'strength', label: 'Strength' },
	{ value: 'jump_boost', label: 'Jump boost' },
	{ value: 'regeneration', label: 'Regeneration' },
	{ value: 'resistance', label: 'Resistance' },
	{ value: 'fire_resistance', label: 'Fire resistance' },
	{ value: 'water_breathing', label: 'Water breathing' },
	{ value: 'invisibility', label: 'Invisibility' },
	{ value: 'night_vision', label: 'Night vision' },
	{ value: 'saturation', label: 'Saturation' },
	{ value: 'absorption', label: 'Absorption' },
	{ value: 'health_boost', label: 'Health boost' },
	{ value: 'glowing', label: 'Glowing' },
	{ value: 'levitation', label: 'Levitation' },
	{ value: 'slow_falling', label: 'Slow falling' },
	{ value: 'slowness', label: 'Slowness' },
	{ value: 'mining_fatigue', label: 'Mining fatigue' },
	{ value: 'nausea', label: 'Nausea' },
	{ value: 'blindness', label: 'Blindness' },
	{ value: 'hunger', label: 'Hunger' },
	{ value: 'weakness', label: 'Weakness' },
	{ value: 'poison', label: 'Poison' },
	{ value: 'wither', label: 'Wither' },
];

export const XP_UNITS = ['points', 'levels'] as const;
export type XpUnit = (typeof XP_UNITS)[number];

const isXpUnit = (value: string | undefined): value is XpUnit => XP_UNITS.includes(value as XpUnit);

/** The selector for everyone online. */
const EVERYONE = '@a';

export const buildFeedCommand = (player: string | undefined) =>
	forPlayer(player, (name) => `effect give ${name} saturation 1 10`);

export const buildClearInventoryCommand = (player: string | undefined) =>
	forPlayer(player, (name) => `clear ${name}`);

/** `tp <player> <target>`; `null` for an unsafe name or a player sent to themselves (names ignore case). */
export const buildTeleportToPlayerCommand = (player: string | undefined, target: string | undefined) =>
	target !== undefined &&
	isValidPlayerName(target) &&
	target.toLowerCase() !== player?.toLowerCase()
		? forPlayer(player, (name) => `tp ${name} ${target}`)
		: null;

export const buildTeleportToCoordsCommand = (
	player: string | undefined,
	x: string | undefined,
	y: string | undefined,
	z: string | undefined,
): string | null => {
	const px = parseToyboxNumber(x, COORDINATE_RULE);
	const py = parseToyboxNumber(y, HEIGHT_RULE);
	const pz = parseToyboxNumber(z, COORDINATE_RULE);
	if (px === null || py === null || pz === null) return null;
	return forPlayer(player, (name) => `tp ${name} ${px} ${py} ${pz}`);
};

export const buildGiveCommand = (
	player: string | undefined,
	item: string | undefined,
	count: string | undefined,
): string | null => {
	const id = normalizeItemId(item);
	const amount = parseToyboxNumber(count, GIVE_COUNT_RULE);
	return id === null || amount === null ? null : forPlayer(player, (name) => `give ${name} ${id} ${amount}`);
};

/** `experience add` (1.13+; older versions use a different `xp` syntax). */
export const buildExperienceCommand = (
	player: string | undefined,
	amount: string | undefined,
	unit: string | undefined,
): string | null => {
	const value = parseToyboxNumber(amount, XP_AMOUNT_RULE);
	return value === null || !isXpUnit(unit) ? null : forPlayer(player, (name) => `experience add ${name} ${value} ${unit}`);
};

export const buildEffectGiveCommand = (
	player: string | undefined,
	effect: string | undefined,
	seconds: string | undefined,
	amplifier: string | undefined,
): string | null => {
	const known = STATUS_EFFECTS.some((entry) => entry.value === effect);
	const duration = parseToyboxNumber(seconds, EFFECT_SECONDS_RULE);
	const level = parseToyboxNumber(amplifier, EFFECT_AMPLIFIER_RULE);
	if (!known || duration === null || level === null) return null;
	return forPlayer(player, (name) => `effect give ${name} ${effect} ${duration} ${level}`);
};

export const buildHealAllCommand = () => `effect give ${EVERYONE} instant_health 1 10`;
export const buildFeedAllCommand = () => `effect give ${EVERYONE} saturation 1 10`;
export const buildClearEffectsAllCommand = () => `effect clear ${EVERYONE}`;
export const buildGameModeAllCommand = (mode: string | undefined): string | null =>
	isGameMode(mode) ? `gamemode ${mode} ${EVERYONE}` : null;

/** Everyone else to `target` (the target is left out of the selector). */
export const buildTeleportAllCommand = (target: string | undefined): string | null =>
	target !== undefined && isValidPlayerName(target) ? `tp ${EVERYONE}[name=!${target}] ${target}` : null;

// ---- Messages ----

/** `title` (1.8), the `actionbar` title (1.11) and custom boss bars (1.13, the Toybox countdowns). */
export const TITLE_VERSION = '1.8';
export const ACTIONBAR_VERSION = '1.11';
export const BOSSBAR_VERSION = '1.13';

/** The named colors of Minecraft's text components, as the color pickers list them. */
export const TEXT_COLORS = [
	{ value: 'white', label: 'White' },
	{ value: 'yellow', label: 'Yellow' },
	{ value: 'gold', label: 'Gold' },
	{ value: 'green', label: 'Green' },
	{ value: 'dark_green', label: 'Dark green' },
	{ value: 'aqua', label: 'Aqua' },
	{ value: 'dark_aqua', label: 'Dark aqua' },
	{ value: 'blue', label: 'Blue' },
	{ value: 'dark_blue', label: 'Dark blue' },
	{ value: 'light_purple', label: 'Light purple' },
	{ value: 'dark_purple', label: 'Dark purple' },
	{ value: 'red', label: 'Red' },
	{ value: 'dark_red', label: 'Dark red' },
	{ value: 'gray', label: 'Gray' },
	{ value: 'dark_gray', label: 'Dark gray' },
	{ value: 'black', label: 'Black' },
] as const;

export type TextColor = (typeof TEXT_COLORS)[number]['value'];

export const isTextColor = (value: string | undefined): value is TextColor =>
	TEXT_COLORS.some((color) => color.value === value);

/** A swatch for each color (the game's own chat colors). */
export const TEXT_COLOR_HEX: Record<TextColor, string> = {
	white: '#ffffff',
	yellow: '#ffff55',
	gold: '#ffaa00',
	green: '#55ff55',
	dark_green: '#00aa00',
	aqua: '#55ffff',
	dark_aqua: '#00aaaa',
	blue: '#5555ff',
	dark_blue: '#0000aa',
	light_purple: '#ff55ff',
	dark_purple: '#aa00aa',
	red: '#ff5555',
	dark_red: '#aa0000',
	gray: '#aaaaaa',
	dark_gray: '#555555',
	black: '#000000',
};

/**
 * A JSON text component for `tellraw` / `title`, or `null` when nothing is
 * left of the text or the color is unknown. The text is cleaned like a
 * broadcast (one line, capped), and `JSON.stringify` escapes its quotes and
 * backslashes, so it can't end the component early. Those escapes are also
 * valid SNBT, which 1.21.5+ reads in commands. Matches the scheduler's
 * `text_component` in Rust.
 */
export const buildTextComponent = (text: string | undefined, color: string | undefined): string | null => {
	const clean = sanitizeBroadcastText(text ?? '');
	if (!clean || !isTextColor(color)) return null;
	return `{"text":${JSON.stringify(clean)},"color":"${color}"}`;
};

/** A colored chat line to everyone (`tellraw`). */
export const buildColoredMessageCommand = (text: string | undefined, color: string | undefined): string | null => {
	const component = buildTextComponent(text, color);
	return component && `tellraw @a ${component}`;
};

/**
 * A title (and an optional subtitle) across everyone's screen. The subtitle
 * goes first, as the game shows it with the next title; a blank one is sent
 * empty so an earlier subtitle doesn't show again.
 */
export const buildTitleCommands = (
	title: string | undefined,
	subtitle: string | undefined,
	color: string | undefined,
): string[] | null => {
	const main = buildTextComponent(title, color);
	if (!main) return null;
	const sub = buildTextComponent(subtitle, color) ?? '{"text":""}';
	return [`title @a subtitle ${sub}`, `title @a title ${main}`];
};

/** A line above everyone's hotbar. */
export const buildActionbarCommand = (text: string | undefined, color: string | undefined): string | null => {
	const component = buildTextComponent(text, color);
	return component && `title @a actionbar ${component}`;
};
