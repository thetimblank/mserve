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
	type ToyboxLiveState,
	type ToyboxNumberAction,
	type ToyboxRunContext,
	type ToyboxToggleAction,
	getToyboxGamerules,
	isToyboxFormAction,
} from './actions';
import {
	BROADCAST_MAX_LENGTH,
	buildDifficultyCommand,
	buildEffectGiveCommand,
	buildExperienceCommand,
	buildGameruleCommand,
	buildGiveCommand,
	buildTeleportAllCommand,
	buildTeleportToCoordsCommand,
	buildTeleportToPlayerCommand,
	buildTimeSetCommand,
	buildWeatherCommand,
	buildWorldBorderCenterCommand,
	buildWorldBorderSizeCommand,
	buildWorldBorderWarningCommand,
	meetsMinVersion,
	normalizeItemId,
	parseToyboxNumber,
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

const withRules = (gamerules: ToyboxLiveState['gamerules'], version: string | null = null): ToyboxLiveState => ({
	version,
	gamerules,
});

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

	it('shows every section once its unit landed', () => {
		expect(getVisibleToyboxSections().map((section) => section.id)).toEqual([
			'world',
			'game-rules',
			'players',
			'everyone',
			'messages',
			'timers',
			'fun',
			'custom-buttons',
		]);
		// A section shows once it has actions or editors (Timers & schedules and Custom buttons have editors only).
		for (const section of TOYBOX_SECTIONS) {
			expect(getToyboxSectionActions(section.id).length > 0 || section.editors === true).toBe(!section.hidden);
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
			for (const id of [
					'operator',
					'whitelist-add',
					'kick',
					'ban',
					'heal',
					'lightning',
					'feed',
					'clear-inventory',
				]) {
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
		const live = withRules({ keep_inventory: { rule: 'keepInventory', value: false } });
		expect(keep.gamerules).toEqual(['keep_inventory']);
		expect(keep.read(live)).toBe(false);
		expect(keep.read(EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
		expect(keep.build(true, live)).toBe('gamerule keepInventory true');
		expect(keep.build(true, EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
	});
});

describe('player command builders', () => {
	const values = (v: Record<string, string>) => context({ values: v });

	it('builds feed, clear inventory and teleports', () => {
		expect(command('feed').build(context())).toBe('effect give Steve saturation 1 10');
		expect(command('clear-inventory').build(context())).toBe('clear Steve');
		expect(command('teleport-to-player').build(values({ target: 'Alex' }))).toBe('tp Steve Alex');
		expect(command('teleport-to-coords').build(values({ x: '10', y: '64.5', z: '-20' }))).toBe('tp Steve 10 64.5 -20');
	});

	it('refuses a teleport to oneself, to a bad name or from a bad name', () => {
		expect(buildTeleportToPlayerCommand('Steve', 'Steve')).toBeNull();
		expect(buildTeleportToPlayerCommand('Steve', 'steve')).toBeNull();
		expect(buildTeleportToPlayerCommand('Steve', 'Al ex')).toBeNull();
		expect(buildTeleportToPlayerCommand('Steve', 'a;stop')).toBeNull();
		expect(buildTeleportToPlayerCommand('Steve', undefined)).toBeNull();
		expect(buildTeleportToPlayerCommand('bad name', 'Alex')).toBeNull();
	});

	it('refuses coordinates that are not plain numbers inside the world', () => {
		for (const bad of ['', 'x', '1e5', '~', '~5', '0x10', '1 2', '10\nstop', '99999999999', '30000001']) {
			expect(buildTeleportToCoordsCommand('Steve', bad, '64', '0')).toBeNull();
			expect(buildTeleportToCoordsCommand('Steve', '0', '64', bad)).toBeNull();
		}
		expect(buildTeleportToCoordsCommand('Steve', '0', '5000', '0')).toBeNull();
		expect(buildTeleportToCoordsCommand('Steve', '0', '-64', '0')).toBe('tp Steve 0 -64 0');
		expect(buildTeleportToCoordsCommand('Steve', '-0', '64', '0')).toBe('tp Steve 0 64 0');
		expect(buildTeleportToCoordsCommand('Steve', '1.2345', '64', '0')).toBeNull();
	});

	it('builds give from a plain item id and a count', () => {
		expect(command('give-item').build(values({ item: 'diamond', count: '5' }))).toBe('give Steve diamond 5');
		expect(buildGiveCommand('Steve', ' Minecraft:Diamond_Sword ', '1')).toBe('give Steve minecraft:diamond_sword 1');
		for (const item of ['', 'dia mond', 'diamond{Enchantments:[]}', 'diamond[x=1]', 'a\nstop', 'diamond;stop', ':diamond']) {
			expect(buildGiveCommand('Steve', item, '1')).toBeNull();
			expect(normalizeItemId(item)).toBeNull();
		}
		for (const count of ['0', '-1', '2.5', '2305', '', 'abc']) {
			expect(buildGiveCommand('Steve', 'diamond', count)).toBeNull();
		}
		expect(buildGiveCommand('bad name', 'diamond', '1')).toBeNull();
	});

	it('builds experience with a known unit', () => {
		expect(command('give-xp').build(values({ amount: '30', unit: 'levels' }))).toBe('experience add Steve 30 levels');
		expect(buildExperienceCommand('Steve', '30', 'points')).toBe('experience add Steve 30 points');
		expect(buildExperienceCommand('Steve', '30', 'levels; stop')).toBeNull();
		expect(buildExperienceCommand('Steve', '0', 'points')).toBeNull();
		expect(buildExperienceCommand('Steve', '10001', 'points')).toBeNull();
	});

	it('builds an effect from the effect list, a duration and a strength', () => {
		expect(command('apply-effect').build(values({ effect: 'speed', seconds: '60', amplifier: '2' }))).toBe(
			'effect give Steve speed 60 2',
		);
		expect(buildEffectGiveCommand('Steve', 'speed 1 1\nstop', '60', '2')).toBeNull();
		expect(buildEffectGiveCommand('Steve', 'not_an_effect', '60', '2')).toBeNull();
		expect(buildEffectGiveCommand('Steve', 'speed', '0', '2')).toBeNull();
		expect(buildEffectGiveCommand('Steve', 'speed', '1000001', '2')).toBeNull();
		expect(buildEffectGiveCommand('Steve', 'speed', '60', '256')).toBeNull();
		expect(buildEffectGiveCommand('Steve', 'speed', '60', '-1')).toBeNull();
	});

	it('parses numbers strictly', () => {
		const rule = { min: 0, max: 10, integer: true };
		expect(parseToyboxNumber(' 7 ', rule)).toBe(7);
		expect(parseToyboxNumber('7.5', rule)).toBeNull();
		expect(parseToyboxNumber('11', rule)).toBeNull();
		expect(parseToyboxNumber(undefined, rule)).toBeNull();
	});

	it('asks before clearing an inventory', () => {
		expect(getToyboxAction('clear-inventory')?.confirm?.title(context())).toBe("Clear Steve's inventory?");
		expect(getToyboxAction('clear-inventory')?.destructive).toBe(true);
	});
});

describe('everyone commands', () => {
	const noPlayer = (v: Record<string, string> = {}) => context({ player: null, values: v });

	it('builds each command for all players', () => {
		expect(command('heal-all').build(noPlayer())).toBe('effect give @a instant_health 1 10');
		expect(command('feed-all').build(noPlayer())).toBe('effect give @a saturation 1 10');
		expect(command('clear-effects-all').build(noPlayer())).toBe('effect clear @a');
		expect(command('game-mode-all').build(noPlayer({ mode: 'adventure' }))).toBe('gamemode adventure @a');
		expect(command('teleport-all').build(noPlayer({ target: 'Alex' }))).toBe('tp @a[name=!Alex] Alex');
	});

	it('refuses an unknown game mode and an unsafe teleport target', () => {
		expect(command('game-mode-all').build(noPlayer({ mode: 'hardcore' }))).toBeNull();
		expect(command('game-mode-all').build(noPlayer())).toBeNull();
		for (const target of ['', 'a b', 'a]\nstop', 'Alex,limit=1', 'a_very_long_name_17']) {
			expect(buildTeleportAllCommand(target)).toBeNull();
		}
	});

	it('keeps new actions off the default pins, and multi-field forms off the Overview', () => {
		for (const id of ['feed', 'clear-inventory', 'heal-all', 'feed-all', 'game-mode-all', 'clear-effects-all']) {
			expect(getToyboxAction(id)?.pinnable).toBe(true);
			expect(DEFAULT_TOYBOX_PINS).not.toContain(id);
		}
		for (const id of [
			'teleport-to-player',
			'teleport-to-coords',
			'give-item',
			'give-xp',
			'apply-effect',
			'teleport-all',
		]) {
			expect(getToyboxAction(id)?.pinnable).toBe(false);
		}
	});

	it('only offers Everyone actions that need no player', () => {
		const everyone = getToyboxSectionActions('everyone');
		expect(everyone.length).toBeGreaterThan(0);
		for (const action of everyone) {
			expect(action.needsPlayer).toBe(false);
			expect(action.needsPlayersOnline, action.id).toBe(true);
		}
	});
});

describe('world and game rule actions', () => {
	it('builds the world commands from their inputs', () => {
		expect(command('time-of-day').build(context({ player: null, values: { ticks: '6000' } }))).toBe('time set 6000');
		expect(command('time-of-day').describe(context({ values: { ticks: '18000' } }))).toBe('It is now midnight.');
		expect(command('difficulty').build(context({ values: { difficulty: 'peaceful' } }))).toBe('difficulty peaceful');
		const weather = context({ values: { weather: 'thunder', minutes: '3' }, live: withRules({}, '1.12.2') });
		expect(command('weather').build(weather)).toBe('weather thunder 180');
		expect(command('weather').describe(weather)).toBe('The weather is thunder for 3 min.');
		expect(command('world-border-center').build(context({ values: { x: '0', z: '-64' } }))).toBe(
			'worldborder center 0 -64',
		);
	});

	it('freezes time by turning the daylight cycle off', () => {
		const freeze = getToyboxAction('freeze-time') as ToyboxToggleAction;
		const live = withRules({ advance_time: { rule: 'doDaylightCycle', value: true } });
		expect(freeze.read(live)).toBe(false);
		expect(freeze.build(true, live)).toBe('gamerule doDaylightCycle false');
		expect(freeze.build(false, live)).toBe('gamerule doDaylightCycle true');
	});

	it('reads fire spread from the old rule or the 1.21.11 radius', () => {
		const fire = getToyboxAction('fire-spread') as ToyboxToggleAction;
		const old = withRules({ doFireTick: { rule: 'doFireTick', value: false } });
		expect(fire.read(old)).toBe(false);
		expect(fire.build(true, old)).toBe('gamerule doFireTick true');

		const radius = withRules({
			fire_spread_radius_around_player: { rule: 'fire_spread_radius_around_player', value: -1 },
		});
		expect(fire.read(radius)).toBe(true);
		expect(fire.build(false, radius)).toBe('gamerule fire_spread_radius_around_player 0');
		expect(fire.build(true, radius)).toBe('gamerule fire_spread_radius_around_player 128');
		expect(fire.read(EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
		expect(fire.build(true, EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
	});

	it('sets a number rule within its range', () => {
		const sleep = getToyboxAction('sleep-percentage') as ToyboxNumberAction;
		const live = withRules({ players_sleeping_percentage: { rule: 'players_sleeping_percentage', value: 100 } });
		expect(sleep.read(live)).toBe(100);
		expect(sleep.read(withRules({ players_sleeping_percentage: { rule: 'x', value: true } }))).toBeNull();
		expect(sleep.build(50, live)).toBe('gamerule players_sleeping_percentage 50');
		expect(sleep.build(101, live)).toBeNull();
		expect(sleep.build(50, EMPTY_TOYBOX_LIVE_STATE)).toBeNull();
	});

	it('lists each game rule the actions read once', () => {
		const rules = getToyboxGamerules(TOYBOX_ACTIONS);
		expect(new Set(rules).size).toBe(rules.length);
		expect(rules).toEqual(expect.arrayContaining(['keep_inventory', 'advance_time', 'doFireTick', 'random_tick_speed']));
		expect(getToyboxGamerules([getToyboxAction('time-day')!])).toEqual([]);
	});

	it('only pins actions the Overview can show', () => {
		for (const action of TOYBOX_ACTIONS.filter((entry) => entry.pinnable)) {
			expect(action.kind === 'number' || isToyboxFormAction(action), action.id).toBe(false);
		}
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

	it('gates the 1.13 effect and experience syntax', () => {
		for (const id of ['feed', 'give-xp', 'apply-effect', 'heal-all', 'feed-all', 'clear-effects-all']) {
			const action = getToyboxAction(id)!;
			expect(isToyboxActionSupported(action, '1.12.2')).toBe(false);
			expect(isToyboxActionSupported(action, '1.13')).toBe(true);
		}
		for (const id of ['give-item', 'teleport-to-coords', 'teleport-to-player', 'clear-inventory', 'game-mode-all']) {
			expect(isToyboxActionSupported(getToyboxAction(id)!, '1.8.9')).toBe(true);
		}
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

	it('sets a game rule only by a safe name and a whole number', () => {
		expect(buildGameruleCommand('keepInventory', true)).toBe('gamerule keepInventory true');
		expect(buildGameruleCommand('players_sleeping_percentage', 50)).toBe('gamerule players_sleeping_percentage 50');
		expect(buildGameruleCommand('keepInventory true\nstop', true)).toBeNull();
		expect(buildGameruleCommand('minecraft:keep_inventory', true)).toBeNull();
		expect(buildGameruleCommand(null, true)).toBeNull();
		expect(buildGameruleCommand('randomTickSpeed', 1.5)).toBeNull();
		expect(buildGameruleCommand('randomTickSpeed', Number.NaN)).toBeNull();
	});

	it('reads whole numbers in range only', () => {
		const rule = { min: -10, max: 100, integer: true };
		expect(parseToyboxNumber(' 42 ', rule)).toBe(42);
		expect(parseToyboxNumber('-5', rule)).toBe(-5);
		for (const text of ['', '4.5', '1e3', '101', '12 say hi', undefined]) {
			expect(parseToyboxNumber(text, rule)).toBeNull();
		}
	});

	it('builds the time, difficulty and world border commands', () => {
		expect(buildTimeSetCommand('18000')).toBe('time set 18000');
		expect(buildTimeSetCommand('24001')).toBeNull();
		expect(buildTimeSetCommand('-1')).toBeNull();
		expect(buildDifficultyCommand('hard')).toBe('difficulty hard');
		expect(buildDifficultyCommand('hardcore')).toBeNull();
		expect(buildWorldBorderSizeCommand('2000')).toBe('worldborder set 2000');
		expect(buildWorldBorderSizeCommand('0')).toBeNull();
		expect(buildWorldBorderCenterCommand('-100', '250')).toBe('worldborder center -100 250');
		expect(buildWorldBorderCenterCommand('1', '')).toBeNull();
		expect(buildWorldBorderCenterCommand('1', '30000000')).toBeNull();
		expect(buildWorldBorderWarningCommand('8')).toBe('worldborder warning distance 8');
	});

	it('sends a weather duration in the syntax of the server version', () => {
		expect(buildWeatherCommand('rain', '', '1.21.4')).toBe('weather rain');
		expect(buildWeatherCommand('rain', '10', '1.21.4')).toBe('weather rain 600s');
		expect(buildWeatherCommand('thunder', '2', '1.19.4')).toBe('weather thunder 120s');
		expect(buildWeatherCommand('thunder', '2', '1.19.3')).toBe('weather thunder 120');
		expect(buildWeatherCommand('clear', '5', null)).toBe('weather clear 300s');
		expect(buildWeatherCommand('snow', '5', null)).toBeNull();
		expect(buildWeatherCommand('rain', '0', null)).toBeNull();
		expect(buildWeatherCommand('rain', '5 stop', null)).toBeNull();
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
