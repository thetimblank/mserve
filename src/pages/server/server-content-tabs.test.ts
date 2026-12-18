import { describe, expect, it } from 'vitest';
import { SERVER_TABS, getAvailableServerContentTabs, isServerContentTab } from './server-content-tabs';

describe('server content tab order', () => {
	it('puts Settings before Statistics', () => {
		expect(SERVER_TABS).toEqual([
			'overview',
			'settings',
			'statistics',
			'plugins',
			'mods',
			'worlds',
			'datapacks',
			'backups',
		]);
	});

	it('lists plugin servers in display order', () => {
		expect(getAvailableServerContentTabs('plugin')).toEqual([
			'overview',
			'settings',
			'statistics',
			'plugins',
			'worlds',
			'datapacks',
			'backups',
		]);
	});

	it('swaps Plugins for Mods on modded servers', () => {
		expect(getAvailableServerContentTabs('modded')).toEqual([
			'overview',
			'settings',
			'statistics',
			'mods',
			'worlds',
			'datapacks',
			'backups',
		]);
	});

	it('gives vanilla neither Plugins nor Mods', () => {
		expect(getAvailableServerContentTabs('vanilla')).toEqual([
			'overview',
			'settings',
			'statistics',
			'worlds',
			'datapacks',
			'backups',
		]);
	});

	it('hides Worlds, Datapacks and Backups on a proxy', () => {
		expect(getAvailableServerContentTabs('proxy')).toEqual(['overview', 'settings', 'statistics', 'plugins']);
	});

	it('only returns tabs the router accepts, in SERVER_TABS order', () => {
		for (const kind of ['plugin', 'modded', 'vanilla', 'proxy', undefined]) {
			const tabs = getAvailableServerContentTabs(kind);
			expect(tabs.every(isServerContentTab)).toBe(true);
			expect(tabs).toEqual(SERVER_TABS.filter((tab) => tabs.includes(tab)));
		}
	});
});
