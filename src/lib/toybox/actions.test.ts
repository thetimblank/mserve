import { describe, expect, it } from 'vitest';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	EMPTY_TOYBOX_LIVE_STATE,
	TOYBOX_ACTIONS,
	TOYBOX_GROUPS,
	TOYBOX_SECTIONS,
	getToyboxAction,
	getToyboxSectionActions,
	getToyboxSectionUrl,
	getVisibleToyboxSections,
	isToyboxActionSupported,
	resolveToyboxRunLabel,
	type ToyboxCommandAction,
	type ToyboxRunContext,
	type ToyboxToggleAction,
} from './actions';
import {
	BROADCAST_MAX_LENGTH,
	buildKeepInventoryCommand,
	meetsMinVersion,
	sanitizeBroadcastText,
} from './commands';
import { DEFAULT_TOYBOX_PINS, getPinnedToyboxActions, resolveToyboxPins, setToyboxPin } from './pins';

const steve: OnlinePlayer = { name: 'Steve', isOp: false, isWhitelisted: false };

const context = (over: Partial<ToyboxRunContext> = {}): ToyboxRunContext => ({
	player: steve,
	values: {},
	live: EMPTY_TOYBOX_LIVE_STATE,
	...over,
});

const command = (id: string) => getToyboxAction(id) as ToyboxCommandAction;

describe('toybox registry', () => {
	it('gives every action a unique id in a known section', () => {
		const ids = TOYBOX_ACTIONS.map((action) => action.id);
		expect(new Set(ids).size).toBe(ids.length);
		const sections = new Set(TOYBOX_SECTIONS.map((section) => section.id));
		for (const action of TOYBOX_ACTIONS) expect(sections.has(action.section)).toBe(true);
	});

	it('sorts the sections into the four groups', () => {
		expect(TOYBOX_GROUPS.map((group) => group.title)).toEqual(['World', 'Players', 'Events', 'Yours']);
		const groups = new Set(TOYBOX_GROUPS.map((group) => group.id));
		for (const section of TOYBOX_SECTIONS) expect(groups.has(section.group)).toBe(true);
	});

	it('hides the sections later units fill, and only those', () => {
		expect(getVisibleToyboxSections().map((section) => section.id)).toEqual([
			'world',
			'game-rules',
			'players',
			'messages',
		]);
		for (const section of TOYBOX_SECTIONS) {
			expect(getToyboxSectionActions(section.id).length > 0).toBe(!section.hidden);
		}
	});

	it('puts player actions in the Players section only', () => {
		for (const action of TOYBOX_ACTIONS) expect(action.needsPlayer).toBe(action.section === 'players');
	});

	it('has no em dash in any UI copy', () => {
		for (const action of TOYBOX_ACTIONS) {
			expect(`${action.label} ${action.description} ${action.confirm?.description ?? ''}`).not.toContain('—');
		}
		for (const section of TOYBOX_SECTIONS) expect(`${section.title} ${section.description}`).not.toContain('—');
	});

	it('deep-links to a section of the Toybox tab', () => {
		expect(getToyboxSectionUrl('my server', 'players')).toBe('/servers/my%20server/toybox#players');
	});
});

describe('toybox action commands', () => {
	it('builds the world commands', () => {
		expect(command('time-day').build(context())).toBe('time set day');
		expect(command('time-night').build(context())).toBe('time set night');
		expect(command('weather-clear').build(context())).toBe('weather clear');
		expect(command('save-world').build(context())).toBe('save-all');
	});

	it('builds each player command', () => {
		expect(command('operator').build(context())).toBe('op Steve');
		expect(command('operator').build(context({ player: { ...steve, isOp: true } }))).toBe('deop Steve');
		expect(command('whitelist-add').build(context())).toBe('whitelist add Steve');
		expect(command('kick').build(context())).toBe('kick Steve');
		expect(command('ban').build(context())).toBe('ban Steve');
		expect(command('lightning').build(context())).toBe('execute at Steve run summon lightning_bolt');
		expect(command('heal').build(context())).toBe('effect give Steve instant_health 1 10');
		expect(command('game-mode').build(context({ values: { mode: 'creative' } }))).toBe('gamemode creative Steve');
	});

	it('refuses names that could inject another command', () => {
		for (const name of ['', 'two words', 'Steve\nstop', 'a;op b', 'Stéve', 'a_very_long_name_17']) {
			const player = { ...steve, name };
			for (const id of ['operator', 'whitelist-add', 'kick', 'ban', 'heal', 'lightning']) {
				expect(command(id).build(context({ player }))).toBeNull();
			}
		}
	});

	it('refuses an unknown game mode and a missing player', () => {
		expect(command('game-mode').build(context({ values: { mode: 'hardcore' } }))).toBeNull();
		expect(command('kick').build(context({ player: null }))).toBeNull();
	});

	it('labels and describes by the player', () => {
		expect(resolveToyboxRunLabel(command('operator'), context())).toBe('Make operator');
		expect(resolveToyboxRunLabel(command('operator'), context({ player: { ...steve, isOp: true } }))).toBe(
			'Remove operator',
		);
		expect(resolveToyboxRunLabel(command('kick'), context())).toBe('Kick');
		expect(command('game-mode').describe(context({ values: { mode: 'spectator' } }))).toBe(
			'Steve is now in Spectator mode.',
		);
		expect(getToyboxAction('whitelist-add')?.unavailableFor?.({ ...steve, isWhitelisted: true })).toBe(
			'Already on the whitelist.',
		);
		expect(getToyboxAction('whitelist-add')?.unavailableFor?.(steve)).toBeNull();
	});

	it('asks before a ban or an IP ban', () => {
		expect(getToyboxAction('ban')?.confirm?.title(context())).toBe('Ban Steve?');
		expect(getToyboxAction('ban-ip')?.confirm?.title(context())).toBe("Ban Steve's IP address?");
		expect(getToyboxAction('kick')?.confirm).toBeUndefined();
	});

	it('broadcasts sanitized text', () => {
		expect(command('broadcast').build(context({ values: { message: 'Restart\nin 5' } }))).toBe('say Restart in 5');
		expect(command('broadcast').build(context({ values: { message: ' \n ' } }))).toBeNull();
		expect(command('broadcast').build(context())).toBeNull();
	});

	it('toggles keep inventory with the rule name the server understood', () => {
		const keep = getToyboxAction('keep-inventory') as ToyboxToggleAction;
		const live = { keepInventory: false, keepInventoryRule: 'keep_inventory' };
		expect(keep.read(live)).toBe(false);
		expect(keep.read(EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
		expect(keep.build(true, live)).toBe('gamerule keep_inventory true');
		expect(keep.build(true, EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
	});
});

describe('version gating', () => {
	it('splits heal and lightning at Minecraft 1.13', () => {
		const heal = getToyboxAction('heal')!;
		expect(isToyboxActionSupported(heal, '1.12.2')).toBe(false);
		expect(isToyboxActionSupported(heal, '1.8.9')).toBe(false);
		expect(isToyboxActionSupported(heal, '1.13')).toBe(true);
		expect(isToyboxActionSupported(heal, 'Paper 1.20.4')).toBe(true);
		expect(isToyboxActionSupported(getToyboxAction('kick')!, '1.8.9')).toBe(true);
	});

	it('treats year-based and unknown versions as new', () => {
		expect(meetsMinVersion('26.1', '1.13')).toBe(true);
		expect(meetsMinVersion(null, '1.13')).toBe(true);
		expect(meetsMinVersion('snapshot', '1.13')).toBe(true);
		expect(meetsMinVersion('1.20.4', '1.20.5')).toBe(false);
		expect(meetsMinVersion('1.20.5', '1.20.5')).toBe(true);
	});
});

describe('command builders', () => {
	it('turns line breaks and control characters into spaces', () => {
		const nul = String.fromCharCode(0);
		const lineSeparator = String.fromCharCode(0x2028);
		expect(sanitizeBroadcastText(`x${nul}y${lineSeparator}z`)).toBe('x y z');
	});

	it('caps the broadcast length', () => {
		expect(sanitizeBroadcastText('x'.repeat(400))).toHaveLength(BROADCAST_MAX_LENGTH);
	});

	it('refuses an unknown keep inventory rule', () => {
		expect(buildKeepInventoryCommand('keepInventory', true)).toBe('gamerule keepInventory true');
		expect(buildKeepInventoryCommand('keepInventory true\nstop', true)).toBeNull();
		expect(buildKeepInventoryCommand(null, true)).toBeNull();
	});
});

describe('pins', () => {
	it('pins exactly the old Overview panels plus Ban IP by default', () => {
		expect([...DEFAULT_TOYBOX_PINS].sort()).toEqual(
			[
				'time-day',
				'time-night',
				'weather-clear',
				'save-world',
				'keep-inventory',
				'broadcast',
				'operator',
				'whitelist-add',
				'game-mode',
				'heal',
				'lightning',
				'kick',
				'ban',
				'ban-ip',
			].sort(),
		);
	});

	it('uses the defaults only when nothing is stored', () => {
		expect(resolveToyboxPins(null)).toBe(DEFAULT_TOYBOX_PINS);
		expect(resolveToyboxPins([])).toEqual([]);
		expect(resolveToyboxPins(['kick'])).toEqual(['kick']);
	});

	it('pins and unpins without losing ids it does not know', () => {
		expect(setToyboxPin(['custom:x'], 'kick', true)).toEqual(['custom:x', 'kick']);
		expect(setToyboxPin(['custom:x', 'kick'], 'kick', false)).toEqual(['custom:x']);
		const pins = ['kick'];
		expect(setToyboxPin(pins, 'kick', true)).toBe(pins);
		expect(setToyboxPin(pins, 'ban', false)).toBe(pins);
	});

	it('splits pinned actions between the two Overview panels, in registry order', () => {
		const pins = ['ban', 'time-night', 'kick', 'unknown-action', 'broadcast'];
		expect(getPinnedToyboxActions(pins, { needsPlayer: false }).map((action) => action.id)).toEqual([
			'time-night',
			'broadcast',
		]);
		expect(getPinnedToyboxActions(pins, { needsPlayer: true }).map((action) => action.id)).toEqual([
			'kick',
			'ban',
		]);
	});
});
