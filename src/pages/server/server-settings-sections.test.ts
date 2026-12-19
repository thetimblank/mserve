import { describe, expect, it } from 'vitest';

import { EXPERIENCE_LEVELS } from '@/data/user';
import { resolveSectionHash } from '@/components/settings/settings-layout';

import {
	LEGACY_SECTION_HASHES,
	LOCKED_SECTION_IDS,
	getBaseSections,
	isSectionLockedWhileRunning,
	getTelemetryRconSection,
} from './server-settings-sections';

const ids = (kind: Parameters<typeof getBaseSections>[0], level: Parameters<typeof getBaseSections>[1]) =>
	getBaseSections(kind, level).map((section) => section.id);

describe('LEGACY_SECTION_HASHES', () => {
	it('sends the merged and renamed sections to their new page', () => {
		const resolve = (hash: string) => resolveSectionHash(hash, LEGACY_SECTION_HASHES);
		expect(resolve('#provider-telemetry')).toBe('telemetry-rcon');
		expect(resolve('#rcon')).toBe('telemetry-rcon');
		expect(resolve('#tunnel')).toBe('network');
		expect(resolve('#upnp')).toBe('network');
		expect(resolve('#router-forwarding')).toBe('network');
		expect(resolve('#java')).toBe('java-provider');
	});

	it('only points at sections that exist, and never shadows a current section', () => {
		const everyLevel = EXPERIENCE_LEVELS.flatMap((level) =>
			(['plugin', 'proxy'] as const).flatMap((kind) => ids(kind, level)),
		);
		for (const [oldHash, target] of Object.entries(LEGACY_SECTION_HASHES)) {
			expect(everyLevel).toContain(target);
			expect(everyLevel).not.toContain(oldHash);
		}
	});
});

describe('getBaseSections', () => {
	it('lists Java & Provider and Network for every tier, in place of the old sections', () => {
		for (const level of EXPERIENCE_LEVELS) {
			const list = ids('plugin', level);
			expect(list).toContain('java-provider');
			expect(list).toContain('network');
			for (const gone of ['java', 'provider-telemetry', 'rcon', 'tunnel', 'router-forwarding']) {
				expect(list).not.toContain(gone);
			}
		}
	});

	it('shows Telemetry & RCON from Standard up', () => {
		expect(ids('plugin', 'beginner')).not.toContain('telemetry-rcon');
		expect(ids('plugin', 'standard')).toContain('telemetry-rcon');
		expect(ids('plugin', 'advanced')).toContain('telemetry-rcon');
	});

	it('keeps Location Advanced only', () => {
		expect(ids('plugin', 'standard')).not.toContain('location');
		expect(ids('plugin', 'advanced')).toContain('location');
	});

	it('keeps the telemetry page for a proxy but drops sleep mode and the security audit', () => {
		const list = ids('proxy', 'standard');
		expect(list).toContain('telemetry-rcon');
		expect(list).not.toContain('sleep');
		expect(list).not.toContain('security');
		expect(ids('plugin', 'standard')).toEqual(expect.arrayContaining(['sleep', 'security']));
	});
});

describe('getTelemetryRconSection', () => {
	it('is Telemetry & RCON for a normal server and only Telemetry for a proxy', () => {
		const withRcon = getTelemetryRconSection(true);
		const proxy = getTelemetryRconSection(false);
		expect(withRcon.title).toBe('Telemetry & RCON');
		expect(proxy.title).toBe('Telemetry');
		expect(withRcon.id).toBe(proxy.id);
		expect(withRcon.keywords).toContain('rcon');
		expect(proxy.keywords).not.toContain('rcon');
	});
});

describe('LOCKED_SECTION_IDS', () => {
	it('leaves the sections that stage their saves editable while the server runs', () => {
		for (const id of ['general', 'java-provider', 'telemetry-rcon', 'server-properties', 'network'] as const) {
			expect(LOCKED_SECTION_IDS.has(id)).toBe(false);
		}
	});

	it('keeps Location, the Danger zone and the other config files locked', () => {
		for (const id of ['location', 'danger-zone', 'ops-json', 'bukkit-yml'] as const) {
			expect(LOCKED_SECTION_IDS.has(id)).toBe(true);
		}
	});

	it('locks a proxy\'s Server list (its message lives in its own config file), not a game server\'s', () => {
		expect(isSectionLockedWhileRunning('server-list', 'proxy')).toBe(true);
		expect(isSectionLockedWhileRunning('server-list', 'plugin')).toBe(false);
		expect(isSectionLockedWhileRunning('general', 'plugin')).toBe(false);
	});

	it('leaves Sleep Mode editable while the server runs, since it saves on its own', () => {
		expect(LOCKED_SECTION_IDS.has('sleep')).toBe(false);
	});
});
