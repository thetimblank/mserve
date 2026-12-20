import { describe, expect, it } from 'vitest';
import { SERVER_TABS, getAvailableServerContentTabs, isServerContentTab } from './server-content-tabs';

describe('server content tab order', () => {
	it('puts Settings before Statistics, and the Toybox after it', () => {
		expect(SERVER_TABS).toEqual([
			'overview',
			'network',
			'settings',
			'statistics',
			'toybox',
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
			'toybox',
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
			'toybox',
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
			'toybox',
			'worlds',
			'datapacks',
			'backups',
		]);
	});

	it('gives a proxy the Network tab after Overview, and hides the Toybox, Worlds, Datapacks and Backups', () => {
		expect(getAvailableServerContentTabs('proxy')).toEqual([
			'overview',
			'network',
			'settings',
			'statistics',
			'plugins',
		]);
	});

	it('keeps Network off every non-proxy server', () => {
		for (const kind of ['plugin', 'modded', 'vanilla', undefined]) {
			expect(getAvailableServerContentTabs(kind)).not.toContain('network');
		}
	});

	it('only returns tabs the router accepts, in SERVER_TABS order', () => {
		for (const kind of ['plugin', 'modded', 'vanilla', 'proxy', undefined]) {
			const tabs = getAvailableServerContentTabs(kind);
			expect(tabs.every(isServerContentTab)).toBe(true);
			expect(tabs).toEqual(SERVER_TABS.filter((tab) => tabs.includes(tab)));
		}
	});
});
