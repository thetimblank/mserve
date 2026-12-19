import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import {
	clearJoinPrompts,
	dismissJoinPrompt,
	getJoinPrompts,
	noteJoinPromptLine,
	resetJoinPrompts,
	useJoinPrompts,
} from './join-prompt-store';
import { JOIN_PROMPT_AUTO_HIDE_MS, JOIN_PROMPT_PULSE_MS, isJoinPromptPulsing } from './join-prompts';

const DIR = 'C:/servers/a';
const attempt = (player: string) =>
	`[stdout] [12:00:01 INFO]: Disconnecting ${player} (/10.0.0.2:51234): You are not whitelisted on this server!`;

afterEach(() => {
	resetJoinPrompts();
});

describe('join prompt store', () => {
	it('records join attempts per server, and nothing else', () => {
		expect(noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled', 1_000)).toBe(true);
		expect(noteJoinPromptLine(DIR, '[stdout] [12:00:01 INFO]: Steve joined the game', 'until-handled')).toBe(false);
		expect(getJoinPrompts(DIR).map((prompt) => prompt.player)).toEqual(['Steve']);
		expect(getJoinPrompts('C:/servers/b')).toEqual([]);
	});

	it('records nothing while the setting is off', () => {
		noteJoinPromptLine(DIR, attempt('Steve'), 'off');
		expect(getJoinPrompts(DIR)).toEqual([]);
	});

	it('clears on dismiss (or add) and on server stop', () => {
		noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled', 1_000);
		noteJoinPromptLine(DIR, attempt('Alex'), 'until-handled', 1_000);
		dismissJoinPrompt(DIR, 'steve');
		expect(getJoinPrompts(DIR).map((prompt) => prompt.player)).toEqual(['Alex']);
		clearJoinPrompts(DIR);
		expect(getJoinPrompts(DIR)).toEqual([]);
	});
});

describe('useJoinPrompts', () => {
	beforeEach(() => {
		vi.useFakeTimers();
		vi.setSystemTime(new Date('2026-12-19T12:00:00Z'));
	});
	afterEach(() => {
		vi.useRealTimers();
	});

	it('shows an attempt as it arrives, pulsing, and stops the pulse after five seconds', () => {
		const { result } = renderHook(() => useJoinPrompts(DIR, 'until-handled'));
		expect(result.current.prompts).toEqual([]);

		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		});
		const [prompt] = result.current.prompts;
		expect(prompt.player).toBe('Steve');
		expect(isJoinPromptPulsing(prompt, result.current.now)).toBe(true);

		act(() => {
			vi.advanceTimersByTime(JOIN_PROMPT_PULSE_MS + 100);
		});
		expect(isJoinPromptPulsing(result.current.prompts[0], result.current.now)).toBe(false);
	});

	it('re-pulses the same row on a repeat attempt', () => {
		const { result } = renderHook(() => useJoinPrompts(DIR, 'until-handled'));
		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
			vi.advanceTimersByTime(JOIN_PROMPT_PULSE_MS + 100);
		});
		expect(isJoinPromptPulsing(result.current.prompts[0], result.current.now)).toBe(false);

		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		});
		expect(result.current.prompts).toHaveLength(1);
		expect(result.current.prompts[0].attempts).toBe(2);
		expect(isJoinPromptPulsing(result.current.prompts[0], result.current.now)).toBe(true);
	});

	it('auto-hide drops the row a minute after the last attempt; until-handled keeps it', () => {
		const autoHide = renderHook(() => useJoinPrompts(DIR, 'auto-hide'));
		const untilHandled = renderHook(() => useJoinPrompts(DIR, 'until-handled'));
		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'auto-hide');
		});
		expect(autoHide.result.current.prompts).toHaveLength(1);

		// Each wake-up (the pulse ending, then the hide) is its own timer.
		act(() => {
			vi.advanceTimersByTime(JOIN_PROMPT_PULSE_MS + 100);
		});
		expect(autoHide.result.current.prompts).toHaveLength(1);
		act(() => {
			vi.advanceTimersByTime(JOIN_PROMPT_AUTO_HIDE_MS - JOIN_PROMPT_PULSE_MS);
		});
		expect(autoHide.result.current.prompts).toEqual([]);
		expect(untilHandled.result.current.prompts).toHaveLength(1);
	});

	it('off hides rows at once, and they come back when it is turned on again', () => {
		noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		const { result, rerender } = renderHook(({ mode }) => useJoinPrompts(DIR, mode), {
			initialProps: { mode: 'off' as 'off' | 'until-handled' },
		});
		expect(result.current.prompts).toEqual([]);
		rerender({ mode: 'until-handled' });
		expect(result.current.prompts.map((prompt) => prompt.player)).toEqual(['Steve']);
	});
});
