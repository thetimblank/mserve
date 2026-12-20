import { describe, expect, it } from 'vitest';
import {
	EMPTY_TOYBOX_LIVE_STATE,
	getToyboxAction,
	isToyboxActionSupported,
	isToyboxFormAction,
	type ToyboxCommandAction,
	type ToyboxRunContext,
} from './actions';
import {
	BROADCAST_MAX_LENGTH,
	buildActionbarCommand,
	buildColoredMessageCommand,
	buildTextComponent,
	buildTitleCommands,
	isTextColor,
} from './commands';
import {
	createToyboxId,
	formatCountdownClock,
	resolveCountdownRemaining,
	switchToyboxActionType,
	newToyboxTimer,
} from './schedules';

const command = (id: string) => getToyboxAction(id) as ToyboxCommandAction;

const context = (values: Record<string, string>): ToyboxRunContext => ({
	player: null,
	values,
	live: EMPTY_TOYBOX_LIVE_STATE,
});

describe('toybox message builders', () => {
	it('escapes quotes and backslashes inside the text component', () => {
		expect(buildTextComponent('Say "hi" \\ bye', 'gold')).toBe('{"text":"Say \\"hi\\" \\\\ bye","color":"gold"}');
		// `"}` can't close the component early and add a key of its own.
		const component = buildTextComponent('x"},"clickEvent":{"action":"run_command","value":"/op me', 'red');
		expect(Object.keys(JSON.parse(component!))).toEqual(['text', 'color']);
	});

	it('keeps every command on one line and refuses blank text or an unknown color', () => {
		const line = buildColoredMessageCommand('one\ntwo\r\nthree\u2028four', 'aqua');
		expect(line).toBe('tellraw @a {"text":"one two three four","color":"aqua"}');
		expect(line).not.toMatch(/[\n\r\u2028]/);
		expect(buildColoredMessageCommand(' \n ', 'aqua')).toBeNull();
		expect(buildColoredMessageCommand('hi', '#ff0000')).toBeNull();
		expect(buildColoredMessageCommand('hi', 'red; op me')).toBeNull();
		expect(isTextColor('light_purple')).toBe(true);
	});

	it('caps the text at the chat limit', () => {
		const component = buildTextComponent('a'.repeat(400), 'white')!;
		expect(JSON.parse(component).text).toHaveLength(BROADCAST_MAX_LENGTH);
	});

	it('sends the subtitle before the title, empty when none was typed', () => {
		expect(buildTitleCommands('Welcome', 'to the server', 'gold')).toEqual([
			'title @a subtitle {"text":"to the server","color":"gold"}',
			'title @a title {"text":"Welcome","color":"gold"}',
		]);
		expect(buildTitleCommands('Welcome', '  ', 'gold')).toEqual([
			'title @a subtitle {"text":""}',
			'title @a title {"text":"Welcome","color":"gold"}',
		]);
		expect(buildTitleCommands('', 'only a subtitle', 'gold')).toBeNull();
	});

	it('builds the action bar line', () => {
		expect(buildActionbarCommand('Soon', 'green')).toBe('title @a actionbar {"text":"Soon","color":"green"}');
	});

	it('runs the message actions from their forms', () => {
		expect(command('message-color').build(context({ message: 'Hi', color: 'gold' }))).toBe(
			'tellraw @a {"text":"Hi","color":"gold"}',
		);
		expect(command('title').build(context({ title: 'Hi', subtitle: '', color: 'white' }))).toHaveLength(2);
		expect(command('actionbar').build(context({ message: 'Hi', color: 'white' }))).toBe(
			'title @a actionbar {"text":"Hi","color":"white"}',
		);
		for (const id of ['message-color', 'title', 'actionbar']) {
			expect(isToyboxFormAction(command(id))).toBe(true);
			expect(command(id).pinnable).toBe(false);
		}
		// Broadcast keeps its id and its pin.
		expect(command('broadcast').pinnable).toBe(true);
	});

	it('gates titles at 1.8 and the action bar at 1.11', () => {
		expect(isToyboxActionSupported(command('title'), '1.7.10')).toBe(false);
		expect(isToyboxActionSupported(command('title'), '1.8.9')).toBe(true);
		expect(isToyboxActionSupported(command('actionbar'), 'Paper 1.10.2')).toBe(false);
		expect(isToyboxActionSupported(command('actionbar'), '1.11')).toBe(true);
		expect(isToyboxActionSupported(command('message-color'), '1.7.10')).toBe(true);
	});
});

describe('toybox schedules helpers', () => {
	it('makes ids the backend takes', () => {
		for (let index = 0; index < 20; index += 1) expect(createToyboxId()).toMatch(/^[A-Za-z0-9_-]{1,64}$/);
		expect(createToyboxId()).not.toBe(createToyboxId());
	});

	it('formats the time left', () => {
		expect(formatCountdownClock(299)).toBe('4:59');
		expect(formatCountdownClock(3723)).toBe('1:02:03');
		expect(formatCountdownClock(-5)).toBe('0:00');
		const countdown = { ...newToyboxTimer(), timerId: null, totalSeconds: 60, remainingSeconds: 60, endsAt: 10_000 };
		expect(resolveCountdownRemaining(countdown, 8_500)).toBe(2);
		expect(resolveCountdownRemaining(countdown, 20_000)).toBe(0);
	});

	it('switches an action type with fresh values and keeps an unchanged one', () => {
		const backup = { type: 'backup' } as const;
		expect(switchToyboxActionType(backup, 'backup', [])).toBe(backup);
		expect(switchToyboxActionType(backup, 'restart', [])).toEqual({ type: 'restart', warningMinutes: 5 });
		expect(switchToyboxActionType(backup, 'start-timer', [newToyboxTimer()])).toMatchObject({ type: 'start-timer' });
		expect(switchToyboxActionType(backup, 'command', [])).toEqual({ type: 'command', command: '' });
	});
});
