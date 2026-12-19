/**
 * Saves an editor's changes as they're made, with no Save button.
 *
 * A change made from a control (a checkbox, select, button or dialog) saves at
 * once. A change typed into a field saves after a pause (`delayMs`), or right
 * away when the field loses focus: the editor calls `flush` from its `onBlur`.
 * With `delayMs: null` typed changes wait for `flush` alone (a player-list row,
 * whose name must never be looked up half typed).
 *
 * Saves never overlap: one asked for while another runs follows it. A save that
 * fails (an invalid edit, a backend error) is not retried on its own until the
 * next edit; `retry` tries it again as it is (the indicator's Retry button). A
 * change still unsaved when the editor unmounts is saved then; if that can't
 * work, `onAbandoned` says so (the editor toasts that it was not saved).
 */
import React from 'react';

export type AutoSaveStatus = 'idle' | 'saving' | 'saved' | 'failed';

/** The pause after the last keystroke before a typed change saves. */
export const AUTO_SAVE_DELAY_MS = 800;

/** How long "Saved" stays up after a save. */
const SAVED_VISIBLE_MS = 2500;

const NOT_A_KEY = Symbol('not-a-key');

const NON_TEXT_INPUT_TYPES = new Set(['checkbox', 'radio', 'button', 'submit', 'reset', 'file', 'color', 'image']);

/** A field the user types into (or drags): a change there waits for a pause or a blur. */
export const isTextEntryElement = (element: Element | null): boolean => {
	if (!(element instanceof HTMLElement)) return false;
	if (element.isContentEditable || element.getAttribute('role') === 'slider') return true;
	if (element instanceof HTMLTextAreaElement) return true;
	if (element instanceof HTMLInputElement) return !NON_TEXT_INPUT_TYPES.has(element.type);
	return false;
};

type RunOptions = {
	/** Save even though the editor is locked now (a save asked for before it was). */
	ignoreEnabled?: boolean;
	/** Save an edit whose last save failed, as it is. */
	retry?: boolean;
};

type UseAutoSaveOptions = {
	/** Changes with every edit (a value, or the editor state's identity); equal keys are the same edit. */
	changeKey: unknown;
	/** There is something to save. */
	isDirty: boolean;
	/** Off while loading or locked: nothing saves. */
	enabled?: boolean;
	/** The pause after typing; `null` saves typed changes only on `flush`. */
	delayMs?: number | null;
	/** Writes the change. Throw to fail it (the editor shows why). */
	save: () => Promise<void>;
	/** The editor unmounted with a change that could not be saved. */
	onAbandoned?: (error: unknown) => void;
};

export const useAutoSave = ({
	changeKey,
	isDirty,
	enabled = true,
	delayMs = AUTO_SAVE_DELAY_MS,
	save,
	onAbandoned,
}: UseAutoSaveOptions) => {
	const [status, setStatus] = React.useState<AutoSaveStatus>('idle');
	const [flushTick, setFlushTick] = React.useState(0);
	const [followUpTick, setFollowUpTick] = React.useState(0);

	// Read by saves that outlive the render that asked for them.
	const latestRef = React.useRef({ changeKey, isDirty, enabled, save, onAbandoned });
	latestRef.current = { changeKey, isDirty, enabled, save, onAbandoned };

	const savedKeyRef = React.useRef<unknown>(NOT_A_KEY);
	const failedKeyRef = React.useRef<unknown>(NOT_A_KEY);
	const lastErrorRef = React.useRef<unknown>(null);
	const inFlightRef = React.useRef(false);
	/** A save asked for while one ran, with what it may skip; null when none waits. */
	const followUpRef = React.useRef<RunOptions | null>(null);
	/** The options of the follow-up that the next render runs. */
	const followUpOptionsRef = React.useRef<RunOptions>({});
	const mountedRef = React.useRef(true);

	/** Whether the latest edit still needs a save (not saved, and not failed as it is). */
	const isUnsaved = React.useCallback(({ ignoreEnabled = false, retry = false }: RunOptions = {}) => {
		const latest = latestRef.current;
		return (
			(ignoreEnabled || latest.enabled) &&
			latest.isDirty &&
			!Object.is(latest.changeKey, savedKeyRef.current) &&
			(retry || !Object.is(latest.changeKey, failedKeyRef.current))
		);
	}, []);

	const run = React.useCallback(
		async (options: RunOptions = {}): Promise<void> => {
			if (inFlightRef.current) {
				// The follow-up was asked for while saving was allowed: it still runs if
				// the editor got locked in the meantime (the backend stages it).
				const queued = followUpRef.current;
				followUpRef.current = { ignoreEnabled: true, retry: Boolean(queued?.retry || options.retry) };
				return;
			}
			if (!isUnsaved(options)) return;

			const { changeKey: key, save: saveChange } = latestRef.current;
			inFlightRef.current = true;
			if (mountedRef.current) setStatus('saving');
			try {
				await saveChange();
				savedKeyRef.current = key;
				failedKeyRef.current = NOT_A_KEY;
				if (mountedRef.current) setStatus('saved');
			} catch (err) {
				failedKeyRef.current = key;
				lastErrorRef.current = err;
				if (mountedRef.current) {
					setStatus('failed');
				} else {
					latestRef.current.onAbandoned?.(err);
				}
			} finally {
				inFlightRef.current = false;
			}

			const followUp = followUpRef.current;
			if (!followUp) return;
			followUpRef.current = null;
			if (mountedRef.current) {
				// After the next render, so the follow-up sees the state this save left.
				followUpOptionsRef.current = followUp;
				setFollowUpTick((tick) => tick + 1);
			} else {
				await run(followUp);
			}
		},
		[isUnsaved],
	);

	/** Saves now (after the current render), e.g. when a field loses focus. */
	const flush = React.useCallback(() => setFlushTick((tick) => tick + 1), []);

	React.useEffect(() => {
		if (flushTick > 0) void run();
	}, [flushTick, run]);

	React.useEffect(() => {
		if (followUpTick > 0) void run(followUpOptionsRef.current);
	}, [followUpTick, run]);

	// Each edit: save now, after a pause, or on the next flush.
	React.useEffect(() => {
		if (!enabled || !isDirty) return;
		if (Object.is(changeKey, savedKeyRef.current) || Object.is(changeKey, failedKeyRef.current)) return;
		if (!isTextEntryElement(document.activeElement)) {
			void run();
			return;
		}
		if (delayMs === null) return;
		const timer = window.setTimeout(() => void run(), delayMs);
		return () => window.clearTimeout(timer);
	}, [changeKey, delayMs, enabled, isDirty, run]);

	// Nothing left to save (changed back, or reloaded): a failure no longer applies.
	React.useEffect(() => {
		if (!isDirty && status === 'failed') setStatus('idle');
	}, [isDirty, status]);

	React.useEffect(() => {
		if (status !== 'saved') return;
		const timer = window.setTimeout(() => setStatus('idle'), SAVED_VISIBLE_MS);
		return () => window.clearTimeout(timer);
	}, [status]);

	// Leaving with a change: save it (also while locked: the backend stages it),
	// or say it could not be.
	React.useEffect(() => {
		mountedRef.current = true;
		return () => {
			mountedRef.current = false;
			const latest = latestRef.current;
			if (!latest.isDirty || Object.is(latest.changeKey, savedKeyRef.current)) return;
			if (Object.is(latest.changeKey, failedKeyRef.current)) {
				latest.onAbandoned?.(lastErrorRef.current);
				return;
			}
			void run({ ignoreEnabled: true });
		};
	}, [run]);

	/**
	 * Saves the state of the last render now, for a moment the next render
	 * can't wait for (a sheet closing hides its fields, so they stop counting).
	 */
	const saveNow = React.useCallback(() => run(), [run]);

	/** Tries a failed save again as it is (a file that was in use, a lookup that timed out). */
	const retry = React.useCallback(() => run({ retry: true }), [run]);

	return { status, flush, saveNow, retry, isSaving: status === 'saving' };
};
