/**
 * The Toybox's Fun actions, part of the registry in `./actions.ts`: the Fun
 * section's events for everyone online, plus a launch and a mob drop for one
 * player (in the Players section, so they sit in each player's menu too).
 * The commands come from `./fun.ts`, which the backend scheduler mirrors for
 * a schedule's random fun event. Ids are pin keys: never rename one.
 */
import { ArrowUpFromLine, Bird, CloudLightning, PartyPopper, Shuffle } from 'lucide-react';
import type { ToyboxCommandAction, ToyboxInput } from './actions';
import {
	DEFAULT_RANDOM_TELEPORT_RANGE,
	FUN_MOBS,
	FUN_VERSION,
	RANDOM_TELEPORT_RANGES,
	buildFunEventCommands,
} from './fun';

const mobInput: ToyboxInput = { kind: 'choice', id: 'mob', label: 'Mob', options: FUN_MOBS };

const describeMob = (value: string | undefined) =>
	FUN_MOBS.find((mob) => mob.value === value)?.label.toLowerCase() ?? value;

/** Defaults every Fun action shares: 1.13+ syntax, nothing pinned until you pin it. */
const fun = {
	kind: 'command',
	minVersion: FUN_VERSION,
	pinnable: true,
	defaultPinned: false,
} as const;

export const FUN_ACTIONS: readonly ToyboxCommandAction[] = [
	{
		...fun,
		id: 'fireworks',
		section: 'fun',
		label: 'Fireworks',
		description: 'Rockets burst in the sky above every online player.',
		icon: PartyPopper,
		needsPlayer: false,
		needsPlayersOnline: true,
		inputs: [],
		build: (context) => buildFunEventCommands('fireworks', {}, context.live.version),
		describe: () => 'Fireworks for everyone.',
	},
	{
		...fun,
		id: 'lightning-storm',
		section: 'fun',
		label: 'Lightning storm',
		description: 'Lightning strikes around every online player, not on them.',
		icon: CloudLightning,
		needsPlayer: false,
		needsPlayersOnline: true,
		confirm: {
			title: () => 'Start a lightning storm?',
			description:
				'Lightning strikes a few blocks from every online player. It can hurt mobs it hits and set grass or wood on fire nearby.',
			confirmLabel: 'Start storm',
		},
		inputs: [],
		build: (context) => buildFunEventCommands('lightning-storm', {}, context.live.version),
		describe: () => 'Lightning storm started.',
	},
	{
		...fun,
		id: 'mob-drop',
		section: 'fun',
		label: 'Mob drop',
		description: 'Three friendly mobs drop from above every online player.',
		icon: Bird,
		needsPlayer: false,
		needsPlayersOnline: true,
		inputs: [mobInput],
		build: (context) => buildFunEventCommands('mob-drop', { mob: context.values.mob }, context.live.version),
		describe: (context) => `Dropped ${describeMob(context.values.mob)} on everyone.`,
	},
	{
		...fun,
		id: 'launch',
		section: 'fun',
		label: 'Launch everyone',
		description: 'A short hop into the air, then a slow fall with no fall damage.',
		icon: ArrowUpFromLine,
		needsPlayer: false,
		needsPlayersOnline: true,
		inputs: [],
		build: (context) => buildFunEventCommands('launch', {}, context.live.version),
		describe: () => 'Launched everyone.',
	},
	{
		...fun,
		id: 'random-teleport',
		section: 'fun',
		label: 'Random teleport',
		description: 'Spreads everyone online to random spots around the world spawn.',
		icon: Shuffle,
		needsPlayer: false,
		needsPlayersOnline: true,
		confirm: {
			title: () => 'Teleport everyone to a random spot?',
			description:
				'Every online player lands on solid ground somewhere around the world spawn, at least 10 blocks from each other, far from where they were. Players in the Nether or the End can end up in the Overworld.',
			confirmLabel: 'Teleport everyone',
		},
		inputs: [{ kind: 'choice', id: 'range', label: 'How far', options: RANDOM_TELEPORT_RANGES }],
		build: (context) =>
			buildFunEventCommands(
				'random-teleport',
				{ range: context.values.range ?? DEFAULT_RANDOM_TELEPORT_RANGE },
				context.live.version,
			),
		describe: () => 'Teleported everyone to random spots.',
	},
];

/** The Fun actions on one player (the registry lists them with the other player actions, before the destructive ones). */
export const FUN_PLAYER_ACTIONS: readonly ToyboxCommandAction[] = [
	{
		...fun,
		id: 'launch-player',
		section: 'players',
		label: 'Launch into the air',
		description: 'A short hop up, then a slow fall with no fall damage.',
		icon: ArrowUpFromLine,
		needsPlayer: true,
		inputs: [],
		build: (context) =>
			context.player ? buildFunEventCommands('launch', {}, context.live.version, context.player.name) : null,
		describe: (context) => `Launched ${context.player?.name}.`,
	},
	{
		...fun,
		id: 'mob-drop-player',
		section: 'players',
		label: 'Drop mobs',
		description: 'Three friendly mobs drop from above the player.',
		icon: Bird,
		needsPlayer: true,
		inputs: [mobInput],
		build: (context) =>
			context.player
				? buildFunEventCommands('mob-drop', { mob: context.values.mob }, context.live.version, context.player.name)
				: null,
		describe: (context) => `Dropped ${describeMob(context.values.mob)} on ${context.player?.name}.`,
	},
];
