/**
 * Custom buttons: the user's own Toybox buttons (`customButtons` in
 * `.mserve-toybox.json`, edited in the Custom buttons section). A button is a
 * name, a color, one or more console commands run in order, a target and an
 * optional confirm:
 *
 * - `none`: the commands as they are (`{player}` can't be filled in, so a
 *   button that uses it doesn't run).
 * - `player`: for one player you pick, `{player}` replaced by their name.
 * - `each`: the commands for every online player in turn.
 *
 * Each button becomes a registry action (`buildCustomButtonAction`) with the
 * pin id `custom:<id>`, so it pins to the Overview and runs through the same
 * runner as the built-in actions. The backend scheduler runs a button for a
 * schedule with its own copy of `buildCustomButtonCommands`
 * (`support/toybox_scheduler/buttons.rs`); both are tested against the shared
 * vectors in `./toybox-command-vectors.json`.
 */
import { SquareMousePointer } from 'lucide-react';
import { isValidPlayerName } from '@/lib/console-events';
import type { ToyboxCommandAction, ToyboxRunContext } from './actions';
import { MAX_CUSTOM_COMMAND_LENGTH, type ToyboxCustomButton } from './schedules';

/** Pins of custom buttons are `custom:<button id>`. */
export const CUSTOM_BUTTON_PIN_PREFIX = 'custom:';
/** Replaced by a player's name in a button's commands. */
export const PLAYER_PLACEHOLDER = '{player}';

export const getCustomButtonPinId = (button: Pick<ToyboxCustomButton, 'id'>) => `${CUSTOM_BUTTON_PIN_PREFIX}${button.id}`;

/**
 * A typed command as one console line, or `null` when nothing is left: control
 * characters and line separators become spaces, whitespace collapses, the line
 * is capped at the command limit, and leading slashes are dropped (the
 * console takes commands without one). Matches the scheduler's
 * `custom_command` in Rust.
 */
export const buildCustomCommandLine = (command: string | undefined): string | null => {
	const spaced = Array.from(command ?? '', (char) => (/[\u0000-\u001f\u007f-\u009f\u2028\u2029]/.test(char) ? ' ' : char));
	const collapsed = spaced.join('').split(/\s+/).filter(Boolean).join(' ');
	const capped = Array.from(collapsed).slice(0, MAX_CUSTOM_COMMAND_LENGTH).join('').trim();
	const line = capped.replace(/^\/+/, '').trim();
	return line || null;
};

/** Who a button runs for: the picked player, or the names of everyone online. */
export type CustomButtonRunTarget = { player?: string | null; players?: readonly string[] | null };

/**
 * The console lines a button sends, in order, or `null` when it can't run:
 * no command left, `{player}` without a player target, an unsafe name, a
 * `player` button without a player, or an `each` button without a list of
 * who is online (or with no one online).
 */
export const buildCustomButtonCommands = (
	button: Pick<ToyboxCustomButton, 'commands' | 'target'>,
	target: CustomButtonRunTarget,
): string[] | null => {
	const lines = button.commands.map(buildCustomCommandLine).filter((line): line is string => line !== null);
	if (lines.length === 0) return null;
	const forPlayer = (name: string) => lines.map((line) => line.split(PLAYER_PLACEHOLDER).join(name));
	switch (button.target) {
		case 'none':
			return lines.some((line) => line.includes(PLAYER_PLACEHOLDER)) ? null : lines;
		case 'player':
			return target.player && isValidPlayerName(target.player) ? forPlayer(target.player) : null;
		case 'each': {
			const names = (target.players ?? []).filter(isValidPlayerName);
			return names.length > 0 ? names.flatMap(forPlayer) : null;
		}
	}
};

/** The button's name, or a stand-in while it is blank. */
export const resolveCustomButtonLabel = (button: Pick<ToyboxCustomButton, 'name'>) =>
	button.name.trim() || 'Custom button';

const describeTarget = (button: ToyboxCustomButton) => {
	const count = button.commands.filter((command) => buildCustomCommandLine(command) !== null).length;
	const commands = `${count} ${count === 1 ? 'command' : 'commands'}`;
	if (button.target === 'player') return `Runs ${commands} for a player you pick.`;
	if (button.target === 'each') return `Runs ${commands} for each online player.`;
	return `Runs ${commands}.`;
};

/**
 * The button as a registry action: pinnable, a player menu item when it
 * targets a picked player, disabled while no one is online when it runs for
 * each player. `context.players` carries who is online for `each`.
 */
export const buildCustomButtonAction = (button: ToyboxCustomButton): ToyboxCommandAction => {
	const label = resolveCustomButtonLabel(button);
	const runTarget = (context: ToyboxRunContext): CustomButtonRunTarget => ({
		player: context.player?.name ?? null,
		players: context.players ?? null,
	});
	return {
		id: getCustomButtonPinId(button),
		section: 'custom-buttons',
		kind: 'command',
		label,
		description: describeTarget(button),
		icon: SquareMousePointer,
		color: button.color,
		needsPlayer: button.target === 'player',
		needsPlayersOnline: button.target === 'each',
		pinnable: true,
		defaultPinned: false,
		confirm: button.confirm
			? {
					title: (context) => (context.player ? `Run ${label} for ${context.player.name}?` : `Run ${label}?`),
					description:
						button.target === 'each'
							? 'Its commands run for each online player in turn.'
							: 'Its commands are sent to the server console.',
					confirmLabel: 'Run',
				}
			: undefined,
		inputs: [],
		build: (context) => buildCustomButtonCommands(button, runTarget(context)),
		describe: (context) => {
			if (button.target === 'player') return `Ran ${label} for ${context.player?.name}.`;
			if (button.target === 'each') return `Ran ${label} for everyone online.`;
			return `Ran ${label}.`;
		},
	};
};

/** What is wrong with how a button is set up (no command, `{player}` without a player), else `null`. */
export const resolveCustomButtonSetupProblem = (button: Pick<ToyboxCustomButton, 'commands' | 'target'>): string | null => {
	const lines = button.commands.map(buildCustomCommandLine).filter((line): line is string => line !== null);
	if (lines.length === 0) return 'Add a command first.';
	if (button.target === 'none' && lines.some((line) => line.includes(PLAYER_PLACEHOLDER))) {
		return `${PLAYER_PLACEHOLDER} needs a player target. Pick one, or take it out of the commands.`;
	}
	return null;
};

/**
 * A heads-up for a button that runs, but maybe not as meant: on an `each`
 * button a command without `{player}` also runs once per player (`time add`
 * five times with five players online). `null` when there is nothing to say.
 */
export const resolveCustomButtonNote = (button: Pick<ToyboxCustomButton, 'commands' | 'target'>): string | null => {
	if (button.target !== 'each') return null;
	const lines = button.commands.map(buildCustomCommandLine).filter((line): line is string => line !== null);
	return lines.some((line) => !line.includes(PLAYER_PLACEHOLDER))
		? `Commands without ${PLAYER_PLACEHOLDER} also run once for each online player.`
		: null;
};

/** Why a button can't run right now (the server state aside), else `null`. */
export const resolveCustomButtonProblem = (
	button: Pick<ToyboxCustomButton, 'commands' | 'target'>,
	target: CustomButtonRunTarget,
): string | null => {
	const setup = resolveCustomButtonSetupProblem(button);
	if (setup) return setup;
	if (button.target === 'player' && !target.player) return 'Pick a player first.';
	if (button.target === 'each' && !target.players) return 'Needs the list of who is online (RCON).';
	if (button.target === 'each' && target.players?.length === 0) return 'Runs once someone is online.';
	return null;
};
