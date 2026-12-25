/**
 * localStorage helpers shared by the persisted Context stores in `data/`. Every
 * accessor is guarded: storage can be missing or throw (private mode, quota), and
 * the stores must keep working in memory when it does.
 */

export const hasLocalStorage = (): boolean => {
	try {
		return typeof window !== 'undefined' && !!window.localStorage;
	} catch {
		return false;
	}
};

/** Parsed JSON under `key`, or `undefined` when absent, unreadable, or corrupt. */
export const readStoredJson = (key: string): unknown => {
	if (!hasLocalStorage()) return undefined;
	try {
		const stored = window.localStorage.getItem(key);
		return stored ? JSON.parse(stored) : undefined;
	} catch {
		return undefined;
	}
};

/** Writes an already-serialized value; storage errors are ignored. */
export const writeStoredString = (key: string, serialized: string): void => {
	if (!hasLocalStorage()) return;
	try {
		window.localStorage.setItem(key, serialized);
	} catch {
		// Ignore storage errors
	}
};

/** Coerces a persisted date (ISO string or Date) to a Date, falling back to now. */
export const toDate = (value?: string | Date): Date => {
	if (value instanceof Date) return value;
	if (!value) return new Date();
	const parsed = new Date(value);
	return Number.isNaN(parsed.getTime()) ? new Date() : parsed;
};

/** The theme provider's key; every other key the app stores starts with `mserve.`. */
export const THEME_STORAGE_KEY = 'vite-ui-theme';

/** `false` when the user turned automatic error reports off (see `lib/sentry.ts`). */
export const AUTO_REPORTS_STORAGE_KEY = 'mserve.errorReports.v1';

/**
 * Removes everything the app keeps in localStorage, including stores added later.
 * Error reports the user turned off stay off: a reset must not opt them back in.
 */
export const clearAppStorage = (): void => {
	const keepsReportsOff = readStoredJson(AUTO_REPORTS_STORAGE_KEY) === false;
	try {
		const keys = Array.from({ length: localStorage.length }, (_, index) => localStorage.key(index));
		for (const key of keys) {
			if (key && (key.startsWith('mserve.') || key === THEME_STORAGE_KEY)) localStorage.removeItem(key);
		}
	} catch {
		// Storage unavailable: nothing to clear.
	}
	if (keepsReportsOff) writeStoredString(AUTO_REPORTS_STORAGE_KEY, 'false');
};
