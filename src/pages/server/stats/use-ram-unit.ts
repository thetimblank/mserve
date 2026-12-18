import React from 'react';

import { readStoredJson, writeStoredString } from '@/lib/local-storage';

import { RAM_UNIT_STORAGE_KEY, type RamUnit } from './stats-utils';

const readStoredRamUnit = (): RamUnit => {
	const stored = readStoredJson(RAM_UNIT_STORAGE_KEY);
	return stored === 'bytes' ? 'bytes' : 'pct';
};

/** The Memory chart's Percent / Value choice, persisted in localStorage. */
export const useRamUnit = (): [RamUnit, (unit: RamUnit) => void] => {
	const [unit, setUnit] = React.useState<RamUnit>(readStoredRamUnit);
	const update = React.useCallback((next: RamUnit) => {
		setUnit(next);
		writeStoredString(RAM_UNIT_STORAGE_KEY, JSON.stringify(next));
	}, []);
	return [unit, update];
};
