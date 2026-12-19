import { describe, expect, it } from 'vitest';
import {
	isJoinPromptPulsing,
	JOIN_PROMPT_AUTO_HIDE_MS,
	JOIN_PROMPT_PULSE_MS,
	nextJoinPromptChangeIn,
	normalizeWhitelistJoinPrompt,
	noteJoinAttempt,
	parseNotWhitelistedPlayer,
	removeJoinPrompt,
	visibleJoinPrompts,
	type JoinPrompt,
} from './join-prompts';

const T0 = 1_000_000;

describe('parseNotWhitelistedPlayer', () => {
	it('reads the player from every server family', () => {
		expect(
			parseNotWhitelistedPlayer(
				'[stdout] [12:00:01 INFO]: Disconnecting Steve (/10.0.0.2:51234): You are not whitelisted on this server!',
			),
		).toBe('Steve');
		expect(
			parseNotWhitelistedPlayer(
				'[stdout] [12:00:01] [Server thread/INFO]: Alex (/10.0.0.3:5000) lost connection: You are not white-listed on this server!',
			),
		).toBe('Alex');
		expect(
			parseNotWhitelistedPlayer(
				'[stdout] [12:00:01] [Server thread/INFO]: com.mojang.authlib.GameProfile@1[id=abc,name=Notch,properties={}] (/10.0.0.4:5000) lost connection: You are not white-listed on this server!',
			),
		).toBe('Notch');
	});

	it('ignores other lines and a player faking one in chat', () => {
		expect(parseNotWhitelistedPlayer('[stdout] [12:00:01 INFO]: Steve joined the game')).toBeNull();
		expect(
			parseNotWhitelistedPlayer(
				'[stdout] [12:00:01 INFO]: <Steve> Disconnecting Alex (/1.2.3.4:5): You are not whitelisted on this server!',
			),
		).toBeNull();
		expect(parseNotWhitelistedPlayer('> whitelist add Steve')).toBeNull();
	});
});

describe('noteJoinAttempt', () => {
	it('adds a prompt per player', () => {
		const prompts = noteJoinAttempt(noteJoinAttempt([], 'Steve', T0), 'Alex', T0 + 10);
		expect(prompts).toEqual([
			{ player: 'Steve', lastAt: T0, attempts: 1 },
			{ player: 'Alex', lastAt: T0 + 10, attempts: 1 },
		]);
	});

	it('folds a repeat attempt into the same prompt with a fresh pulse', () => {
		const first = noteJoinAttempt(noteJoinAttempt([], 'Steve', T0), 'Alex', T0);
		const repeat = noteJoinAttempt(first, 'steve', T0 + 30_000);
		expect(repeat).toEqual([
			{ player: 'Alex', lastAt: T0, attempts: 1 },
			{ player: 'steve', lastAt: T0 + 30_000, attempts: 2 },
		]);
		expect(isJoinPromptPulsing(repeat[1], T0 + 30_000 + 1_000)).toBe(true);
	});

	it('reads the lines one attempt logs as one attempt', () => {
		const first = noteJoinAttempt([], 'Steve', T0);
		expect(noteJoinAttempt(first, 'Steve', T0 + 20)).toBe(first);
	});
});

describe('removeJoinPrompt', () => {
	it('drops the player, whatever the case', () => {
		const prompts = noteJoinAttempt(noteJoinAttempt([], 'Steve', T0), 'Alex', T0);
		expect(removeJoinPrompt(prompts, 'STEVE').map((prompt) => prompt.player)).toEqual(['Alex']);
		expect(removeJoinPrompt(prompts, 'Notch')).toBe(prompts);
	});
});

describe('visibleJoinPrompts', () => {
	const prompts: JoinPrompt[] = [
		{ player: 'Steve', lastAt: T0, attempts: 1 },
		{ player: 'Alex', lastAt: T0 + 50_000, attempts: 1 },
	];

	it('until handled: keeps every prompt, newest first', () => {
		const later = T0 + 10 * JOIN_PROMPT_AUTO_HIDE_MS;
		expect(visibleJoinPrompts(prompts, 'until-handled', later).map((p) => p.player)).toEqual(['Alex', 'Steve']);
	});

	it('auto-hide: hides a prompt a minute after its last attempt', () => {
		expect(visibleJoinPrompts(prompts, 'auto-hide', T0 + 59_000).map((p) => p.player)).toEqual(['Alex', 'Steve']);
		expect(visibleJoinPrompts(prompts, 'auto-hide', T0 + JOIN_PROMPT_AUTO_HIDE_MS).map((p) => p.player)).toEqual([
			'Alex',
		]);
		expect(visibleJoinPrompts(prompts, 'auto-hide', T0 + 50_000 + JOIN_PROMPT_AUTO_HIDE_MS)).toEqual([]);
	});

	it('off: shows nothing', () => {
		expect(visibleJoinPrompts(prompts, 'off', T0)).toEqual([]);
	});
});

describe('pulse and the next change', () => {
	const prompt: JoinPrompt = { player: 'Steve', lastAt: T0, attempts: 1 };

	it('pulses for five seconds after an attempt', () => {
		expect(isJoinPromptPulsing(prompt, T0)).toBe(true);
		expect(isJoinPromptPulsing(prompt, T0 + JOIN_PROMPT_PULSE_MS - 1)).toBe(true);
		expect(isJoinPromptPulsing(prompt, T0 + JOIN_PROMPT_PULSE_MS)).toBe(false);
	});

	it('wakes up when the pulse ends, then when an auto-hide prompt goes', () => {
		expect(nextJoinPromptChangeIn([prompt], 'until-handled', T0 + 1_000)).toBe(4_000);
		expect(nextJoinPromptChangeIn([prompt], 'until-handled', T0 + JOIN_PROMPT_PULSE_MS)).toBeNull();
		expect(nextJoinPromptChangeIn([prompt], 'auto-hide', T0 + JOIN_PROMPT_PULSE_MS)).toBe(
			JOIN_PROMPT_AUTO_HIDE_MS - JOIN_PROMPT_PULSE_MS,
		);
		expect(nextJoinPromptChangeIn([prompt], 'off', T0)).toBeNull();
	});
});

describe('normalizeWhitelistJoinPrompt', () => {
	it('defaults anything unknown to until-handled', () => {
		expect(normalizeWhitelistJoinPrompt('auto-hide')).toBe('auto-hide');
		expect(normalizeWhitelistJoinPrompt('off')).toBe('off');
		expect(normalizeWhitelistJoinPrompt(undefined)).toBe('until-handled');
		expect(normalizeWhitelistJoinPrompt('sometimes')).toBe('until-handled');
	});
});
