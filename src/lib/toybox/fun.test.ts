import { describe, expect, it } from 'vitest';
import {
	EMPTY_TOYBOX_LIVE_STATE,
	TOYBOX_ACTIONS,
	getToyboxAction,
	isToyboxActionSupported,
	isToyboxFormAction,
	type ToyboxCommandAction,
	type ToyboxRunContext,
} from './actions';
import { FUN_EVENTS, FUN_EVENT_LABELS, buildFunEventCommands, isFunEvent, type FunEventOptions } from './fun';
import vectors from './toybox-command-vectors.json';

type FunVector = {
	event: string;
	version: string | null;
	player: string | null;
	options: FunEventOptions;
	commands: string[] | null;
};

const command = (id: string) => getToyboxAction(id) as ToyboxCommandAction;

const context = (version: string | null, values: Record<string, string> = {}, player?: string): ToyboxRunContext => ({
	player: player ? { name: player, isOp: false, isWhitelisted: true } : null,
	values,
	live: { ...EMPTY_TOYBOX_LIVE_STATE, version },
});

describe('fun event builders', () => {
	it('match the vectors the backend scheduler is tested against', () => {
		const cases = vectors.fun as unknown as FunVector[];
		expect(cases.length).toBeGreaterThan(10);
		for (const vector of cases) {
			expect(isFunEvent(vector.event)).toBe(true);
			if (!isFunEvent(vector.event)) continue;
			expect(buildFunEventCommands(vector.event, vector.options, vector.version, vector.player), JSON.stringify(vector)).toEqual(
				vector.commands,
			);
		}
	});

	it('cover every event in the vectors, with a label', () => {
		const tested = new Set((vectors.fun as unknown as FunVector[]).map((vector) => vector.event));
		for (const event of FUN_EVENTS) {
			expect(tested.has(event)).toBe(true);
			expect(FUN_EVENT_LABELS[event]).toBeTruthy();
		}
	});

	it('switch the firework item to data components at 1.20.5', () => {
		const at = (version: string) => buildFunEventCommands('fireworks', {}, version)?.[0] ?? '';
		expect(at('1.20.4')).toContain('Count:1b,tag:{Fireworks:');
		expect(at('1.20.5')).toContain('components:{"minecraft:fireworks":');
		expect(at('1.21.4')).toContain('components:{"minecraft:fireworks":');
	});
});

describe('fun actions', () => {
	const funActions = TOYBOX_ACTIONS.filter((action) => action.section === 'fun');

	it('fill the Fun section with events for everyone, gated to 1.13', () => {
		expect(funActions.map((action) => action.id)).toEqual([
			'fireworks',
			'lightning-storm',
			'mob-drop',
			'launch',
			'random-teleport',
		]);
		for (const action of funActions) {
			expect(action.needsPlayersOnline).toBe(true);
			expect(action.pinnable).toBe(true);
			expect(isToyboxFormAction(action)).toBe(false);
			expect(isToyboxActionSupported(action, '1.12.2')).toBe(false);
			expect(isToyboxActionSupported(action, '1.13')).toBe(true);
		}
	});

	it('ask before a lightning storm or a random teleport', () => {
		expect(command('lightning-storm').confirm?.confirmLabel).toBe('Start storm');
		expect(command('random-teleport').confirm?.confirmLabel).toBe('Teleport everyone');
		expect(command('fireworks').confirm).toBeUndefined();
	});

	it('build through the shared builders, by the server version', () => {
		expect(command('fireworks').build(context('1.20.4'))).toEqual(buildFunEventCommands('fireworks', {}, '1.20.4'));
		expect(command('mob-drop').build(context('1.21.4', { mob: 'cow' }))).toEqual([
			'execute at @a run summon cow ~1 ~5 ~',
			'execute at @a run summon cow ~-1 ~5 ~',
			'execute at @a run summon cow ~ ~5 ~1',
		]);
		expect(command('random-teleport').build(context('1.21.4', { range: '100' }))).toEqual([
			'spreadplayers ~ ~ 10 100 false @a',
		]);
	});

	it('launch and drop mobs on one player from their menu', () => {
		expect(command('launch-player').needsPlayer).toBe(true);
		expect(command('launch-player').build(context('1.21.4', {}, 'Alex'))).toEqual([
			'effect give Alex levitation 1 10 true',
			'effect give Alex slow_falling 8 0 true',
		]);
		expect(command('mob-drop-player').build(context('1.21.4', { mob: 'pig' }, 'Alex'))?.[0]).toBe(
			'execute at Alex run summon pig ~1 ~5 ~',
		);
		expect(command('launch-player').build(context('1.21.4'))).toBeNull();
	});
});
