/**
 * Command builders for the Toybox's Fun events: fireworks, a lightning storm,
 * a mob drop, a short launch and a random teleport. The Fun section's actions
 * (`./fun-actions.ts`) run them from the app; the backend scheduler runs the
 * same events for a schedule's "random fun event" with its own copy of these
 * builders (`support/toybox_scheduler/fun.rs`). Both are tested against the
 * shared vectors in `./toybox-command-vectors.json`, so a change here needs
 * the same change there.
 *
 * Every event uses the 1.13+ command syntax (`execute at`, `effect give`,
 * flattened entity ids such as `firework_rocket`), so none is offered on an
 * older server. Firework rockets carry their item as data components from
 * 1.20.5 and as an NBT `tag` before.
 *
 * A target is `@a` (everyone online) or one valid player name. Every event
 * is harmless by default: mobs are passive, rockets burst high above players
 * (out of reach of their blast), lightning strikes around players rather than
 * on them, and a launch ends in slow falling, so no one takes fall damage.
 */
import { isValidPlayerName } from '@/lib/console-events';
import { MODERN_COMMANDS_VERSION, meetsMinVersion } from './commands';

/** Every Fun event needs the 1.13 syntax. */
export const FUN_VERSION = MODERN_COMMANDS_VERSION;
/** Items became data components in 1.20.5 (`count`, `components`), so a rocket's item changed shape. */
export const FIREWORK_COMPONENTS_VERSION = '1.20.5';

export const FUN_EVENTS = ['fireworks', 'lightning-storm', 'mob-drop', 'launch', 'random-teleport'] as const;
export type FunEvent = (typeof FUN_EVENTS)[number];

export const isFunEvent = (value: string | undefined): value is FunEvent => FUN_EVENTS.includes(value as FunEvent);

export const FUN_EVENT_LABELS: Record<FunEvent, string> = {
	fireworks: 'Fireworks',
	'lightning-storm': 'Lightning storm',
	'mob-drop': 'Mob drop',
	launch: 'Launch',
	'random-teleport': 'Random teleport',
};

/** What a new random fun event picks from: the ones that don't move anyone or start fires. */
export const DEFAULT_RANDOM_FUN_EVENTS: readonly FunEvent[] = ['fireworks', 'mob-drop', 'launch'];

/** Passive mobs every 1.13+ server has (their ids never changed since). */
export const FUN_MOBS = [
	{ value: 'chicken', label: 'Chickens' },
	{ value: 'pig', label: 'Pigs' },
	{ value: 'sheep', label: 'Sheep' },
	{ value: 'cow', label: 'Cows' },
	{ value: 'rabbit', label: 'Rabbits' },
	{ value: 'parrot', label: 'Parrots' },
	{ value: 'turtle', label: 'Turtles' },
] as const;
export type FunMob = (typeof FUN_MOBS)[number]['value'];

export const isFunMob = (value: string | undefined): value is FunMob => FUN_MOBS.some((mob) => mob.value === value);

/** How far from the world spawn a random teleport can land, in blocks. */
export const RANDOM_TELEPORT_RANGES = [
	{ value: '100', label: 'Within 100 blocks' },
	{ value: '500', label: 'Within 500 blocks' },
	{ value: '2000', label: 'Within 2000 blocks' },
] as const;
/** The range a random fun event uses. */
export const DEFAULT_RANDOM_TELEPORT_RANGE = '500';

/** Players are kept at least this far apart by a random teleport. */
const SPREAD_DISTANCE = 10;
const EVERYONE = '@a';

/** `@a`, or the player's name when it is valid; `null` for an unsafe name. */
const resolveTarget = (player: string | null | undefined): string | null => {
	if (player === null || player === undefined) return EVERYONE;
	return isValidPlayerName(player) ? player : null;
};

/** Where the rockets start, around each player, and their colors (red, gold, aqua). */
const ROCKETS = [
	{ offset: '~2 ~2 ~', color: 0xff5555 },
	{ offset: '~-2 ~2 ~', color: 0xffaa00 },
	{ offset: '~ ~2 ~2', color: 0x55ffff },
] as const;
/** Ticks before a rocket bursts: high enough that its blast doesn't reach the player. */
const ROCKET_LIFETIME = 30;

const fireworkItem = (color: number, version: string | null | undefined): string =>
	meetsMinVersion(version, FIREWORK_COMPONENTS_VERSION)
		? `{id:"minecraft:firework_rocket",count:1,components:{"minecraft:fireworks":{flight_duration:1,explosions:[{shape:"large_ball",colors:[I;${color}],has_trail:true,has_twinkle:true}]}}}`
		: `{id:"minecraft:firework_rocket",Count:1b,tag:{Fireworks:{Flight:1b,Explosions:[{Type:1b,Colors:[I;${color}],Trail:1b,Flicker:1b}]}}}`;

export const buildFireworksCommands = (player: string | null | undefined, version: string | null | undefined): string[] | null => {
	const target = resolveTarget(player);
	if (!target) return null;
	return ROCKETS.map(
		(rocket) =>
			`execute at ${target} run summon firework_rocket ${rocket.offset} {LifeTime:${ROCKET_LIFETIME},FireworksItem:${fireworkItem(rocket.color, version)}}`,
	);
};

/** Bolts around each player, about 8 blocks away: close enough to see, too far to hit them. */
const LIGHTNING_OFFSETS = ['~6 ~ ~6', '~-6 ~ ~6', '~6 ~ ~-6', '~-6 ~ ~-6'] as const;

export const buildLightningStormCommands = (player: string | null | undefined): string[] | null => {
	const target = resolveTarget(player);
	if (!target) return null;
	return LIGHTNING_OFFSETS.map((offset) => `execute at ${target} run summon lightning_bolt ${offset}`);
};

/** Three mobs around each player, 5 blocks up: a 2 point fall every mob in the list survives. */
const MOB_OFFSETS = ['~1 ~5 ~', '~-1 ~5 ~', '~ ~5 ~1'] as const;

export const buildMobDropCommands = (player: string | null | undefined, mob: string | undefined): string[] | null => {
	const target = resolveTarget(player);
	if (!target || !isFunMob(mob)) return null;
	return MOB_OFFSETS.map((offset) => `execute at ${target} run summon ${mob} ${offset}`);
};

/**
 * A second of strong levitation, then slow falling for the way down (which
 * also clears the fall). Effects work on every server without plugins, while
 * a player's motion can't be set by command.
 */
export const buildLaunchCommands = (player: string | null | undefined): string[] | null => {
	const target = resolveTarget(player);
	if (!target) return null;
	return [`effect give ${target} levitation 1 10 true`, `effect give ${target} slow_falling 8 0 true`];
};

/**
 * Everyone to a random spot up to `range` blocks from the world spawn (the
 * console's position), at least 10 blocks apart, on the top block (never in
 * a liquid).
 */
export const buildRandomTeleportCommand = (range: string | undefined): string | null =>
	RANDOM_TELEPORT_RANGES.some((entry) => entry.value === range)
		? `spreadplayers ~ ~ ${SPREAD_DISTANCE} ${range} false ${EVERYONE}`
		: null;

export type FunEventOptions = { mob?: string; range?: string };

/**
 * The commands of one Fun event, or `null` when the version is older than
 * 1.13 or an option or name is unsafe. A random teleport always moves
 * everyone.
 */
export const buildFunEventCommands = (
	event: FunEvent,
	options: FunEventOptions,
	version: string | null | undefined,
	player: string | null = null,
): string[] | null => {
	if (!meetsMinVersion(version, FUN_VERSION)) return null;
	switch (event) {
		case 'fireworks':
			return buildFireworksCommands(player, version);
		case 'lightning-storm':
			return buildLightningStormCommands(player);
		case 'mob-drop':
			return buildMobDropCommands(player, options.mob);
		case 'launch':
			return buildLaunchCommands(player);
		case 'random-teleport': {
			const line = buildRandomTeleportCommand(options.range);
			return line ? [line] : null;
		}
	}
};
