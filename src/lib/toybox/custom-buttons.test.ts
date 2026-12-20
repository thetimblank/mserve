import { describe, expect, it } from 'vitest';
import { EMPTY_TOYBOX_LIVE_STATE, type ToyboxRunContext } from './actions';
import {
	buildCustomButtonAction,
	buildCustomButtonCommands,
	buildCustomCommandLine,
	getCustomButtonPinId,
	resolveCustomButtonNote,
	resolveCustomButtonProblem,
	resolveCustomButtonSetupProblem,
} from './custom-buttons';
import { DEFAULT_TOYBOX_PINS, getPinnedToyboxActions } from './pins';
import {
	isSchedulableButton,
	newToyboxCustomButton,
	switchToyboxActionType,
	type ToyboxButtonTarget,
	type ToyboxCustomButton,
} from './schedules';
import vectors from './toybox-command-vectors.json';

type ButtonVector = {
	commands: string[];
	target: ToyboxButtonTarget;
	player: string | null;
	players: string[] | null;
	lines: string[] | null;
};

const button = (over: Partial<ToyboxCustomButton> = {}): ToyboxCustomButton => ({
	id: 'b1',
	name: 'Cake',
	color: 'gold',
	commands: ['give {player} cake'],
	target: 'each',
	confirm: false,
	...over,
});

const context = (over: Partial<ToyboxRunContext> = {}): ToyboxRunContext => ({
	player: null,
	values: {},
	live: EMPTY_TOYBOX_LIVE_STATE,
	...over,
});

describe('custom button commands', () => {
	it('match the vectors the backend scheduler is tested against', () => {
		const cases = vectors.customButtons as unknown as ButtonVector[];
		expect(cases.length).toBeGreaterThan(8);
		for (const vector of cases) {
			expect(
				buildCustomButtonCommands(vector, { player: vector.player, players: vector.players }),
				JSON.stringify(vector),
			).toEqual(vector.lines);
		}
	});

	it('make each typed command one console line without a leading slash', () => {
		expect(buildCustomCommandLine('  /say  hi  ')).toBe('say hi');
		expect(buildCustomCommandLine('say a\u2028b')).toBe('say a b');
		expect(buildCustomCommandLine(' / ')).toBeNull();
		expect(buildCustomCommandLine('x'.repeat(1200))?.length).toBe(1000);
	});

	it('say what keeps a button from running', () => {
		expect(resolveCustomButtonSetupProblem(button({ commands: [' '] }))).toBe('Add a command first.');
		expect(resolveCustomButtonSetupProblem(button({ target: 'none' }))).toContain('{player} needs a player target');
		expect(resolveCustomButtonProblem(button({ target: 'player' }), {})).toBe('Pick a player first.');
		expect(resolveCustomButtonProblem(button(), { players: null })).toContain('RCON');
		expect(resolveCustomButtonProblem(button(), { players: [] })).toBe('Runs once someone is online.');
		expect(resolveCustomButtonProblem(button(), { players: ['Alex'] })).toBeNull();
	});

	it('note that a command without {player} runs once per player on an each button', () => {
		expect(resolveCustomButtonNote(button({ commands: ['give {player} cake', 'time add 6000'] }))).toBe(
			'Commands without {player} also run once for each online player.',
		);
		expect(resolveCustomButtonNote(button())).toBeNull();
		expect(resolveCustomButtonNote(button({ target: 'none', commands: ['time add 6000'] }))).toBeNull();
	});
});

describe('custom button actions', () => {
	it('pin as custom:<id> and only show in a player menu with a player target', () => {
		const each = buildCustomButtonAction(button());
		expect(each.id).toBe('custom:b1');
		expect(getCustomButtonPinId({ id: 'b1' })).toBe('custom:b1');
		expect(each.pinnable).toBe(true);
		expect(each.needsPlayer).toBe(false);
		expect(each.needsPlayersOnline).toBe(true);
		expect(each.color).toBe('gold');
		const picked = buildCustomButtonAction(button({ target: 'player' }));
		expect(picked.needsPlayer).toBe(true);
		expect(picked.needsPlayersOnline).toBe(false);
	});

	it('fill in {player} for the picked player, or for everyone online', () => {
		const picked = buildCustomButtonAction(button({ target: 'player', commands: ['/tp {player} 0 80 0', 'say hi'] }));
		expect(picked.build(context({ player: { name: 'Alex', isOp: false, isWhitelisted: true } }))).toEqual([
			'tp Alex 0 80 0',
			'say hi',
		]);
		expect(picked.describe(context({ player: { name: 'Alex', isOp: false, isWhitelisted: true } }))).toBe(
			'Ran Cake for Alex.',
		);
		const each = buildCustomButtonAction(button());
		expect(each.build(context({ players: ['Alex', 'Steve'] }))).toEqual(['give Alex cake', 'give Steve cake']);
		// Unknown list: it can't run.
		expect(each.build(context())).toBeNull();
		const none = buildCustomButtonAction(button({ target: 'none', commands: ['time set day'] }));
		expect(none.build(context())).toEqual(['time set day']);
	});

	it('ask first only when the button says so', () => {
		expect(buildCustomButtonAction(button()).confirm).toBeUndefined();
		const confirm = buildCustomButtonAction(button({ confirm: true, target: 'player' })).confirm;
		expect(confirm?.title(context({ player: { name: 'Alex', isOp: false, isWhitelisted: true } }))).toBe(
			'Run Cake for Alex?',
		);
	});

	it('join the pinned actions of the Overview panels, after the registry', () => {
		const custom = [buildCustomButtonAction(button()), buildCustomButtonAction(button({ id: 'b2', target: 'player' }))];
		const pins = [...DEFAULT_TOYBOX_PINS, 'custom:b1', 'custom:b2'];
		const world = getPinnedToyboxActions(pins, { needsPlayer: false }, custom);
		expect(world[world.length - 1]?.id).toBe('custom:b1');
		const player = getPinnedToyboxActions(pins, { needsPlayer: true }, custom);
		expect(player[player.length - 1]?.id).toBe('custom:b2');
		// A button that isn't pinned stays off the Overview.
		expect(getPinnedToyboxActions(DEFAULT_TOYBOX_PINS, { needsPlayer: false }, custom).some((a) => a.id.startsWith('custom:'))).toBe(
			false,
		);
	});
});

describe('custom buttons in schedules', () => {
	it('only offer buttons that need no picked player', () => {
		const buttons = [button({ id: 'pick', target: 'player' }), button({ id: 'each' })];
		expect(buttons.filter(isSchedulableButton).map((entry) => entry.id)).toEqual(['each']);
		expect(switchToyboxActionType({ type: 'backup' }, 'custom-button', [], buttons)).toEqual({
			type: 'custom-button',
			buttonId: 'each',
		});
	});

	it('start a random fun event with the events that move no one and start no fires', () => {
		expect(switchToyboxActionType({ type: 'backup' }, 'random-fun-event', [])).toEqual({
			type: 'random-fun-event',
			events: ['fireworks', 'mob-drop', 'launch'],
		});
	});

	it('gives a new button an id that fits a pin', () => {
		const fresh = newToyboxCustomButton();
		expect(getCustomButtonPinId(fresh)).toMatch(/^custom:[A-Za-z0-9-]{1,57}$/);
		expect(fresh.commands).toEqual(['']);
	});
});
