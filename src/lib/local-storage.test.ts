import { afterEach, describe, expect, it } from 'vitest';
import { AUTO_REPORTS_STORAGE_KEY, clearAppStorage, PUBLIC_IP_LOOKUP_STORAGE_KEY, THEME_STORAGE_KEY } from './local-storage';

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

	it.each([AUTO_REPORTS_STORAGE_KEY, PUBLIC_IP_LOOKUP_STORAGE_KEY])('leaves %s off once turned off', (key) => {
		localStorage.setItem('mserve.user.v1', '{}');
		localStorage.setItem(key, 'false');
		clearAppStorage();
		expect(Object.keys(localStorage)).toEqual([key]);
		expect(localStorage.getItem(key)).toBe('false');
	});
});
