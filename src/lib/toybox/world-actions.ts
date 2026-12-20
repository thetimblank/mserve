/**
 * The Toybox's World and Game rules actions, part of the registry in
 * `./actions.ts` (which lists them first). Ids are pin keys: never rename one.
 *
 * Game rules are asked for by their 1.21.11+ snake_case name; `get_gamerules`
 * also tries the older camelCase one, and the reading carries the name the
 * server understood, which the `gamerule` command then uses.
 */
import {
	ArrowDownToLine,
	BedDouble,
	Bomb,
	Clock,
	CloudLightning,
	CloudSun,
	Crosshair,
	Flame,
	Ghost,
	HeartPulse,
	LocateFixed,
	Moon,
	MoonStar,
	PackageCheck,
	RotateCcw,
	Save,
	Scan,
	Skull,
	Snowflake,
	Sprout,
	Sun,
	Swords,
	Trophy,
	TriangleAlert,
	type LucideIcon,
} from 'lucide-react';
import type {
	ToyboxCommandAction,
	ToyboxLiveState,
	ToyboxNumberAction,
	ToyboxSectionId,
	ToyboxToggleAction,
} from './actions';
import {
	DIFFICULTIES,
	DIFFICULTY_LABELS,
	TIME_TICKS_RULE,
	WEATHERS,
	WEATHER_LABELS,
	WEATHER_MINUTES_RULE,
	WORLD_BORDER_CENTER_RULE,
	WORLD_BORDER_SIZE_RULE,
	WORLD_BORDER_WARNING_RULE,
	buildDifficultyCommand,
	buildGameruleCommand,
	buildTimeSetCommand,
	buildWeatherCommand,
	buildWorldBorderCenterCommand,
	buildWorldBorderSizeCommand,
	buildWorldBorderWarningCommand,
	isWeather,
} from './commands';

/** The first version with `/worldborder`. */
const WORLD_BORDER_VERSION = '1.8';

/** The old on/off fire rule. 1.21.11 replaced it with a radius around players. */
const FIRE_TICK_RULE = 'doFireTick';
const FIRE_SPREAD_RADIUS_RULE = 'fire_spread_radius_around_player';
/** The radius rule's default, set when fire spread is turned back on. */
const FIRE_SPREAD_DEFAULT_RADIUS = 128;

const readBoolRule = (live: ToyboxLiveState, rule: string): boolean | null => {
	const value = live.gamerules[rule]?.value;
	return typeof value === 'boolean' ? value : null;
};

const readNumberRule = (live: ToyboxLiveState, rule: string): number | null => {
	const value = live.gamerules[rule]?.value;
	return typeof value === 'number' ? value : null;
};

type RuleToggleSpec = {
	id: string;
	/** The 1.21.11+ name (`get_gamerules` also tries the older one). */
	rule: string;
	section?: ToyboxSectionId;
	label: string;
	description: string;
	icon: LucideIcon;
	minVersion?: string;
	defaultPinned?: boolean;
	/** Checked means the rule is off (Freeze time is `advance_time false`). */
	inverted?: boolean;
	/** The toasts once it was turned on or off (as the checkbox reads). */
	on: string;
	off: string;
};

/** An on/off game rule, as a checkbox. */
const ruleToggle = ({
	rule,
	section = 'game-rules',
	defaultPinned = false,
	inverted = false,
	on,
	off,
	...rest
}: RuleToggleSpec): ToyboxToggleAction => ({
	...rest,
	section,
	kind: 'toggle',
	needsPlayer: false,
	pinnable: true,
	defaultPinned,
	gamerules: [rule],
	read: (live) => {
		const value = readBoolRule(live, rule);
		return value === null ? null : value !== inverted;
	},
	build: (value, live) => buildGameruleCommand(live.gamerules[rule]?.rule, value !== inverted),
	describe: (value) => (value ? on : off),
});

type RuleNumberSpec = Pick<ToyboxNumberAction, 'id' | 'label' | 'description' | 'icon' | 'minVersion' | 'unit' | 'describe'> & {
	rule: string;
	min: number;
	max: number;
};

/**
 * A whole-number game rule, as a field with Set. Not pinnable: the Overview
 * has no number field.
 */
const ruleNumber = ({ rule, min, max, ...rest }: RuleNumberSpec): ToyboxNumberAction => ({
	...rest,
	rule: { min, max, integer: true },
	section: 'game-rules',
	kind: 'number',
	needsPlayer: false,
	pinnable: false,
	defaultPinned: false,
	gamerules: [rule],
	read: (live) => readNumberRule(live, rule),
	build: (value, live) =>
		Number.isInteger(value) && value >= min && value <= max
			? buildGameruleCommand(live.gamerules[rule]?.rule, value)
			: null,
});

const TIME_PRESETS = [
	{ label: 'Sunrise', value: 23000 },
	{ label: 'Day', value: 1000 },
	{ label: 'Noon', value: 6000 },
	{ label: 'Sunset', value: 12000 },
	{ label: 'Night', value: 13000 },
	{ label: 'Midnight', value: 18000 },
] as const;

const worldCommand = (
	action: Omit<ToyboxCommandAction, 'section' | 'kind' | 'needsPlayer'>,
): ToyboxCommandAction => ({ ...action, section: 'world', kind: 'command', needsPlayer: false });

export const WORLD_ACTIONS: readonly (ToyboxCommandAction | ToyboxToggleAction)[] = [
	worldCommand({
		id: 'time-day',
		label: 'Day',
		description: 'Sets the time to morning.',
		icon: Sun,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'time set day',
		describe: () => 'It is now day.',
	}),
	worldCommand({
		id: 'time-night',
		label: 'Night',
		description: 'Sets the time to nightfall.',
		icon: Moon,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'time set night',
		describe: () => 'It is now night.',
	}),
	worldCommand({
		id: 'time-of-day',
		label: 'Time of day',
		description: 'Picks a moment of the day, or an exact time in ticks (0 to 24000).',
		icon: Clock,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'number',
				id: 'ticks',
				label: 'Time',
				rule: TIME_TICKS_RULE,
				defaultValue: '6000',
				unit: 'ticks',
				sliderStep: 100,
				presets: TIME_PRESETS,
			},
		],
		runLabel: () => 'Set time',
		build: (context) => buildTimeSetCommand(context.values.ticks),
		describe: (context) => {
			const preset = TIME_PRESETS.find((entry) => String(entry.value) === context.values.ticks?.trim());
			return preset ? `It is now ${preset.label.toLowerCase()}.` : `Set the time to ${context.values.ticks?.trim()}.`;
		},
	}),
	ruleToggle({
		id: 'freeze-time',
		rule: 'advance_time',
		section: 'world',
		label: 'Freeze time',
		description: 'Stops the sun and moon where they are (the daylight cycle game rule).',
		icon: Snowflake,
		inverted: true,
		on: 'Time is frozen.',
		off: 'Time moves again.',
	}),
	worldCommand({
		id: 'weather-clear',
		label: 'Clear weather',
		description: 'Stops rain and thunder.',
		icon: CloudSun,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'weather clear',
		describe: () => 'The weather is clear.',
	}),
	worldCommand({
		id: 'weather',
		label: 'Weather',
		description: 'Sets clear skies, rain or thunder, for as long as you like.',
		icon: CloudLightning,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'choice',
				id: 'weather',
				label: 'Weather',
				options: WEATHERS.map((weather) => ({ value: weather, label: WEATHER_LABELS[weather] })),
			},
			{
				kind: 'number',
				id: 'minutes',
				label: 'Duration',
				rule: WEATHER_MINUTES_RULE,
				optional: true,
				placeholder: 'Game decides',
				unit: 'min',
			},
		],
		runLabel: () => 'Set weather',
		build: (context) => buildWeatherCommand(context.values.weather, context.values.minutes, context.live.version),
		describe: (context) => {
			const weather = context.values.weather;
			const name = isWeather(weather) ? WEATHER_LABELS[weather].toLowerCase() : weather;
			const minutes = context.values.minutes?.trim();
			return minutes ? `The weather is ${name} for ${minutes} min.` : `The weather is ${name}.`;
		},
	}),
	worldCommand({
		id: 'difficulty',
		label: 'Difficulty',
		description: 'How hard mobs hit, and whether hostile mobs spawn at all (Peaceful).',
		icon: Swords,
		pinnable: true,
		defaultPinned: false,
		inputs: [
			{
				kind: 'choice',
				id: 'difficulty',
				label: 'Difficulty',
				options: DIFFICULTIES.map((difficulty) => ({ value: difficulty, label: DIFFICULTY_LABELS[difficulty] })),
			},
		],
		build: (context) => buildDifficultyCommand(context.values.difficulty),
		describe: (context) => {
			const difficulty = DIFFICULTIES.find((entry) => entry === context.values.difficulty);
			return difficulty ? `The difficulty is now ${DIFFICULTY_LABELS[difficulty]}.` : 'Difficulty changed.';
		},
	}),
	worldCommand({
		id: 'world-border-size',
		label: 'World border size',
		description: 'How wide the playable world is, in blocks, around the border center.',
		icon: Scan,
		minVersion: WORLD_BORDER_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'number',
				id: 'size',
				label: 'Border width',
				rule: WORLD_BORDER_SIZE_RULE,
				defaultValue: '1000',
				unit: 'blocks',
			},
		],
		runLabel: () => 'Set size',
		build: (context) => buildWorldBorderSizeCommand(context.values.size),
		describe: (context) => `The world border is now ${context.values.size?.trim()} blocks wide.`,
	}),
	worldCommand({
		id: 'world-border-center',
		label: 'World border center',
		description: 'The X and Z coordinates the border is centered on.',
		icon: Crosshair,
		minVersion: WORLD_BORDER_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'number',
				id: 'x',
				label: 'X',
				rule: WORLD_BORDER_CENTER_RULE,
				defaultValue: '0',
			},
			{
				kind: 'number',
				id: 'z',
				label: 'Z',
				rule: WORLD_BORDER_CENTER_RULE,
				defaultValue: '0',
			},
		],
		runLabel: () => 'Set center',
		build: (context) => buildWorldBorderCenterCommand(context.values.x, context.values.z),
		describe: (context) =>
			`The world border is now centered on ${context.values.x?.trim()}, ${context.values.z?.trim()}.`,
	}),
	worldCommand({
		id: 'world-border-warning',
		label: 'World border warning',
		description: 'How close to the border, in blocks, players see the red warning.',
		icon: TriangleAlert,
		minVersion: WORLD_BORDER_VERSION,
		pinnable: false,
		defaultPinned: false,
		inputs: [
			{
				kind: 'number',
				id: 'blocks',
				label: 'Warning distance',
				rule: WORLD_BORDER_WARNING_RULE,
				defaultValue: '5',
				unit: 'blocks',
			},
		],
		runLabel: () => 'Set warning',
		build: (context) => buildWorldBorderWarningCommand(context.values.blocks),
		describe: (context) => `Players are warned ${context.values.blocks?.trim()} blocks from the border.`,
	}),
	worldCommand({
		id: 'save-world',
		label: 'Save world',
		description: 'Writes the world to disk now.',
		icon: Save,
		pinnable: true,
		defaultPinned: true,
		inputs: [],
		build: () => 'save-all',
		describe: () => 'World saved.',
	}),
];

export const GAME_RULE_ACTIONS: readonly (ToyboxToggleAction | ToyboxNumberAction)[] = [
	ruleToggle({
		id: 'keep-inventory',
		rule: 'keep_inventory',
		label: 'Keep items after dying',
		description: 'Players keep their items and experience when they die.',
		icon: PackageCheck,
		defaultPinned: true,
		on: 'Players keep their items when they die.',
		off: 'Players drop their items when they die.',
	}),
	ruleToggle({
		id: 'mob-griefing',
		rule: 'mob_griefing',
		label: 'Mob griefing',
		description: 'Creepers blow up blocks, endermen pick them up, and other mobs change the world.',
		icon: Bomb,
		on: 'Mobs can change blocks again.',
		off: 'Mobs no longer change blocks.',
	}),
	{
		id: 'fire-spread',
		section: 'game-rules',
		kind: 'toggle',
		label: 'Fire spread',
		description: 'Fire spreads to nearby blocks and burns out on its own.',
		icon: Flame,
		needsPlayer: false,
		pinnable: true,
		defaultPinned: false,
		gamerules: [FIRE_TICK_RULE, FIRE_SPREAD_RADIUS_RULE],
		read: (live) => {
			const fireTick = readBoolRule(live, FIRE_TICK_RULE);
			if (fireTick !== null) return fireTick;
			const radius = readNumberRule(live, FIRE_SPREAD_RADIUS_RULE);
			return radius === null ? null : radius !== 0;
		},
		build: (value, live) => {
			if (readBoolRule(live, FIRE_TICK_RULE) !== null) {
				return buildGameruleCommand(live.gamerules[FIRE_TICK_RULE]?.rule, value);
			}
			if (readNumberRule(live, FIRE_SPREAD_RADIUS_RULE) === null) return null;
			return buildGameruleCommand(
				live.gamerules[FIRE_SPREAD_RADIUS_RULE]?.rule,
				value ? FIRE_SPREAD_DEFAULT_RADIUS : 0,
			);
		},
		describe: (value) => (value ? 'Fire spreads again.' : 'Fire no longer spreads.'),
	},
	ruleToggle({
		id: 'mob-spawning',
		rule: 'spawn_mobs',
		label: 'Mob spawning',
		description: 'Animals and monsters spawn on their own.',
		icon: Ghost,
		on: 'Mobs spawn again.',
		off: 'Mobs no longer spawn on their own.',
	}),
	ruleToggle({
		id: 'weather-cycle',
		rule: 'advance_weather',
		label: 'Weather changes',
		description: 'Rain and thunder come and go on their own.',
		icon: CloudSun,
		minVersion: '1.11',
		on: 'The weather changes on its own again.',
		off: 'The weather stays as it is.',
	}),
	ruleToggle({
		id: 'natural-regeneration',
		rule: 'natural_health_regeneration',
		label: 'Natural regeneration',
		description: 'Players heal over time while they are well fed.',
		icon: HeartPulse,
		on: 'Players heal over time again.',
		off: 'Players no longer heal over time.',
	}),
	ruleToggle({
		id: 'death-messages',
		rule: 'show_death_messages',
		label: 'Death messages',
		description: 'A chat message tells everyone when a player dies.',
		icon: Skull,
		on: 'Deaths show in chat again.',
		off: 'Deaths no longer show in chat.',
	}),
	ruleToggle({
		id: 'immediate-respawn',
		rule: 'immediate_respawn',
		label: 'Respawn right away',
		description: 'Players skip the death screen and respawn at once.',
		icon: RotateCcw,
		minVersion: '1.15',
		on: 'Players respawn right away.',
		off: 'Players see the death screen again.',
	}),
	ruleToggle({
		id: 'phantoms',
		rule: 'spawn_phantoms',
		label: 'Phantoms',
		description: "Phantoms come for players who haven't slept in a while.",
		icon: MoonStar,
		minVersion: '1.15',
		on: 'Phantoms spawn again.',
		off: 'Phantoms no longer spawn.',
	}),
	ruleToggle({
		id: 'fall-damage',
		rule: 'fall_damage',
		label: 'Fall damage',
		description: 'Players get hurt when they fall.',
		icon: ArrowDownToLine,
		minVersion: '1.15',
		on: 'Falling hurts again.',
		off: 'Falling no longer hurts.',
	}),
	ruleToggle({
		id: 'advancement-messages',
		rule: 'show_advancement_messages',
		label: 'Advancement messages',
		description: 'A chat message tells everyone when a player earns an advancement.',
		icon: Trophy,
		minVersion: '1.12',
		on: 'Advancements show in chat again.',
		off: 'Advancements no longer show in chat.',
	}),
	ruleNumber({
		id: 'sleep-percentage',
		rule: 'players_sleeping_percentage',
		label: 'Players needed to sleep',
		description: 'The share of online players who must sleep to skip the night.',
		icon: BedDouble,
		minVersion: '1.17',
		min: 0,
		max: 100,
		unit: '%',
		describe: (value) => `${value}% of players now need to sleep to skip the night.`,
	}),
	ruleNumber({
		id: 'random-tick-speed',
		rule: 'random_tick_speed',
		label: 'Random tick speed',
		description: 'How fast crops grow, leaves decay and fire burns. The default is 3.',
		icon: Sprout,
		min: 0,
		max: 1000,
		describe: (value) => `Random tick speed is now ${value}.`,
	}),
	ruleNumber({
		id: 'respawn-radius',
		rule: 'respawn_radius',
		label: 'Spawn radius',
		description: 'How far from the world spawn, in blocks, new players appear.',
		icon: LocateFixed,
		minVersion: '1.9',
		min: 0,
		max: 1000,
		unit: 'blocks',
		describe: (value) => `New players now appear within ${value} blocks of spawn.`,
	}),
];
