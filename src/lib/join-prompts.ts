/**
 * The players panel's "tried to join (not whitelisted)" prompts: pure state
 * helpers. A console line the not-whitelisted pattern in `console-events.ts`
 * matches becomes (or refreshes) one prompt per player. The store that keeps
 * them per server is `join-prompt-store.ts`.
 */
import { parseConsoleLine } from './console-events';

/**
 * mserve.json `whitelist_join_prompt`: keep a prompt until it is handled (the
 * default), hide it a minute after the last attempt, or never show one.
 */
export type WhitelistJoinPrompt = 'until-handled' | 'auto-hide' | 'off';

export const DEFAULT_WHITELIST_JOIN_PROMPT: WhitelistJoinPrompt = 'until-handled';

export const WHITELIST_JOIN_PROMPT_OPTIONS: { value: WhitelistJoinPrompt; label: string }[] = [
	{ value: 'until-handled', label: 'Until handled' },
	{ value: 'auto-hide', label: 'Auto-hide after 1 min' },
	{ value: 'off', label: 'Off' },
];

/** How long a prompt pulses after an attempt. */
export const JOIN_PROMPT_PULSE_MS = 5_000;
/** How long an `auto-hide` prompt stays after the last attempt. */
export const JOIN_PROMPT_AUTO_HIDE_MS = 60_000;
/**
 * One attempt logs more than one line (vanilla prints "Disconnecting …" and
 * "… lost connection"): lines this close together are the same attempt.
 */
const SAME_ATTEMPT_MS = 1_000;

export type JoinPrompt = {
	player: string;
	/** Epoch ms of the latest attempt. */
	lastAt: number;
	/** How many attempts this prompt stands for. */
	attempts: number;
};

export const normalizeWhitelistJoinPrompt = (value: unknown): WhitelistJoinPrompt =>
	value === 'auto-hide' || value === 'off' ? value : DEFAULT_WHITELIST_JOIN_PROMPT;

/** The player a console line says was turned away by the whitelist, if any. */
export const parseNotWhitelistedPlayer = (line: string): string | null => {
	const event = parseConsoleLine(line);
	return event?.kind === 'not-whitelisted' && event.player ? event.player : null;
};

const samePlayer = (a: string, b: string) => a.toLowerCase() === b.toLowerCase();

/**
 * Notes one attempt by `player`: a new prompt, or the player's existing one
 * moved to the end with a fresh pulse. Returns the same array when nothing
 * changes (a second line of the same attempt).
 */
export const noteJoinAttempt = (prompts: readonly JoinPrompt[], player: string, now: number): readonly JoinPrompt[] => {
	const existing = prompts.find((prompt) => samePlayer(prompt.player, player));
	if (!existing) return [...prompts, { player, lastAt: now, attempts: 1 }];
	if (now - existing.lastAt < SAME_ATTEMPT_MS) return prompts;
	return [
		...prompts.filter((prompt) => prompt !== existing),
		{ player, lastAt: now, attempts: existing.attempts + 1 },
	];
};

/** The prompts without `player`'s. */
export const removeJoinPrompt = (prompts: readonly JoinPrompt[], player: string): readonly JoinPrompt[] =>
	prompts.some((prompt) => samePlayer(prompt.player, player))
		? prompts.filter((prompt) => !samePlayer(prompt.player, player))
		: prompts;

/** The prompts the panel shows under `mode` at `now`, newest first. */
export const visibleJoinPrompts = (
	prompts: readonly JoinPrompt[],
	mode: WhitelistJoinPrompt,
	now: number,
): JoinPrompt[] => {
	if (mode === 'off') return [];
	const shown =
		mode === 'auto-hide' ? prompts.filter((prompt) => now - prompt.lastAt < JOIN_PROMPT_AUTO_HIDE_MS) : prompts;
	return [...shown].reverse();
};

export const isJoinPromptPulsing = (prompt: JoinPrompt, now: number): boolean =>
	now - prompt.lastAt < JOIN_PROMPT_PULSE_MS;

/**
 * Milliseconds until what the panel shows next changes on its own (a pulse
 * ends, an auto-hide prompt goes), or `null` when nothing will.
 */
export const nextJoinPromptChangeIn = (
	prompts: readonly JoinPrompt[],
	mode: WhitelistJoinPrompt,
	now: number,
): number | null => {
	const upcoming = visibleJoinPrompts(prompts, mode, now)
		.flatMap((prompt) => [
			prompt.lastAt + JOIN_PROMPT_PULSE_MS,
			mode === 'auto-hide' ? prompt.lastAt + JOIN_PROMPT_AUTO_HIDE_MS : Infinity,
		])
		.filter((at) => at > now && Number.isFinite(at));
	return upcoming.length > 0 ? Math.min(...upcoming) - now : null;
};
