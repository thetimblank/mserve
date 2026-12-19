/**
 * App-wide "tried to join (not whitelisted)" prompts per server, keyed by
 * directory. Fed by `ServerRuntimeMonitor` from every live `server-output`
 * line (every experience tier, whether or not the server's page is open) and
 * cleared when the server stops. The players panel reads them with
 * {@link useJoinPrompts}.
 */
import React from 'react';
import {
	nextJoinPromptChangeIn,
	noteJoinAttempt,
	parseNotWhitelistedPlayer,
	removeJoinPrompt,
	visibleJoinPrompts,
	type JoinPrompt,
	type WhitelistJoinPrompt,
} from './join-prompts';

const EMPTY: readonly JoinPrompt[] = [];
/** Prompts kept per server: a flood of attempts must not grow without end. */
const PROMPT_LIMIT = 20;

const promptsByDirectory = new Map<string, readonly JoinPrompt[]>();
const listeners = new Set<() => void>();

const emit = () => {
	for (const listener of listeners) listener();
};

const setPrompts = (directory: string, next: readonly JoinPrompt[]) => {
	if (next === (promptsByDirectory.get(directory) ?? EMPTY)) return;
	if (next.length === 0) promptsByDirectory.delete(directory);
	else promptsByDirectory.set(directory, next.slice(-PROMPT_LIMIT));
	emit();
};

/**
 * Feeds one console line in (`[stdout] …`, as the terminal stores it). Returns
 * whether it was a join attempt. With `mode` off nothing is recorded, so a
 * prompt never appears late when the setting is turned back on.
 */
export const noteJoinPromptLine = (
	directory: string,
	line: string,
	mode: WhitelistJoinPrompt,
	now = Date.now(),
): boolean => {
	const player = parseNotWhitelistedPlayer(line);
	if (!player) return false;
	if (mode === 'off') return true;
	setPrompts(directory, noteJoinAttempt(getJoinPrompts(directory), player, now));
	return true;
};

/** The player was added to the whitelist, or the prompt was dismissed. */
export const dismissJoinPrompt = (directory: string, player: string): void => {
	setPrompts(directory, removeJoinPrompt(getJoinPrompts(directory), player));
};

/** The server stopped (or crashed, or went to sleep): its prompts no longer apply. */
export const clearJoinPrompts = (directory: string): void => {
	setPrompts(directory, EMPTY);
};

export const getJoinPrompts = (directory: string): readonly JoinPrompt[] =>
	promptsByDirectory.get(directory) ?? EMPTY;

/** Forgets every prompt (tests). */
export const resetJoinPrompts = (): void => {
	promptsByDirectory.clear();
	emit();
};

const subscribe = (listener: () => void) => {
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
	};
};

/**
 * The prompts the players panel shows for a server under `mode`, newest
 * first, with `now` for the pulse. Re-renders when a pulse ends or an
 * auto-hide prompt goes.
 */
export const useJoinPrompts = (
	directory: string,
	mode: WhitelistJoinPrompt,
): { prompts: JoinPrompt[]; now: number } => {
	const stored = React.useSyncExternalStore(subscribe, () => getJoinPrompts(directory));
	const [now, setNow] = React.useState(() => Date.now());

	// A new attempt re-reads the clock, so its pulse starts at once.
	React.useEffect(() => {
		setNow(Date.now());
	}, [stored, mode]);

	React.useEffect(() => {
		const wait = nextJoinPromptChangeIn(stored, mode, now);
		if (wait === null) return;
		const timer = window.setTimeout(() => setNow(Date.now()), wait + 50);
		return () => window.clearTimeout(timer);
	}, [stored, mode, now]);

	const prompts = React.useMemo(() => visibleJoinPrompts(stored, mode, now), [stored, mode, now]);
	return { prompts, now };
};
