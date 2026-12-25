import { afterEach, describe, expect, it } from 'vitest';
import { AUTO_REPORTS_STORAGE_KEY, clearAppStorage, THEME_STORAGE_KEY } from './local-storage';

describe('clearAppStorage', () => {
	afterEach(() => localStorage.clear());

	it('removes what the app stored and nothing else', () => {
		localStorage.setItem('mserve.user.v1', '{}');
		localStorage.setItem(THEME_STORAGE_KEY, 'light');
		localStorage.setItem(AUTO_REPORTS_STORAGE_KEY, 'true');
		localStorage.setItem('other', 'kept');
		clearAppStorage();
		expect(Object.keys(localStorage)).toEqual(['other']);
	});

	it('leaves error reports off for someone who turned them off', () => {
		localStorage.setItem('mserve.user.v1', '{}');
		localStorage.setItem(AUTO_REPORTS_STORAGE_KEY, 'false');
		clearAppStorage();
		expect(Object.keys(localStorage)).toEqual([AUTO_REPORTS_STORAGE_KEY]);
		expect(localStorage.getItem(AUTO_REPORTS_STORAGE_KEY)).toBe('false');
	});
});
