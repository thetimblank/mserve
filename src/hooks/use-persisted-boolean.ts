import React from 'react';
import { readStoredJson, writeStoredString } from '@/lib/local-storage';

/**
 * A boolean kept in localStorage under `key` (a `mserve.…` key, so "reset app
 * data" clears it). Falls back to `initial` when nothing usable is stored.
 */
export const usePersistedBoolean = (key: string, initial: boolean) => {
	const [value, setValue] = React.useState<boolean>(() => {
		const stored = readStoredJson(key);
		return typeof stored === 'boolean' ? stored : initial;
	});

	React.useEffect(() => {
		writeStoredString(key, JSON.stringify(value));
	}, [key, value]);

	return [value, setValue] as const;
};
