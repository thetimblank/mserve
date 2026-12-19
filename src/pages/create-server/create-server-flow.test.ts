import { describe, expect, it } from 'vitest';
import { createProvider } from '@/lib/server-provider';
import {
	CREATE_SERVER_SLIDE_INDEX as SLIDE,
	createServerNeedsEula,
	createServerRunsInstaller,
	getCreateServerCurrentStep,
	getCreateServerNextSlide,
	getCreateServerPreviousSlide,
	getCreateServerStepSlides,
	isSameProviderChoice,
	parseCreateServerPreset,
} from './create-server-flow';

describe('create server flow', () => {
	it('walks directory, provider, version, then ram', () => {
		expect(getCreateServerNextSlide(SLIDE.directory, null)).toBe(SLIDE.provider);
		expect(getCreateServerNextSlide(SLIDE.provider, null)).toBe(SLIDE.version);
		expect(getCreateServerNextSlide(SLIDE.version, null)).toBe(SLIDE.ram);
		expect(getCreateServerPreviousSlide(SLIDE.version, null)).toBe(SLIDE.provider);
	});

	it('counts provider and version as separate steps', () => {
		expect(getCreateServerStepSlides(null)).toHaveLength(8);
		expect(getCreateServerCurrentStep(SLIDE.provider, null)).toBe(2);
		expect(getCreateServerCurrentStep(SLIDE.version, null)).toBe(3);
	});

	it('asks how others connect between backups and review (the EULA is a checkbox there)', () => {
		expect(getCreateServerStepSlides(createProvider('paper'))).toEqual([
			SLIDE.directory,
			SLIDE.provider,
			SLIDE.version,
			SLIDE.ram,
			SLIDE.autoRestart,
			SLIDE.backups,
			SLIDE.connect,
			SLIDE.review,
		]);
		expect(getCreateServerNextSlide(SLIDE.backups, null)).toBe(SLIDE.connect);
		expect(getCreateServerNextSlide(SLIDE.connect, null)).toBe(SLIDE.review);
		expect(getCreateServerPreviousSlide(SLIDE.review, null)).toBe(SLIDE.connect);
		expect(getCreateServerPreviousSlide(SLIDE.connect, null)).toBe(SLIDE.backups);
		expect(getCreateServerNextSlide(SLIDE.review, null)).toBe(SLIDE.done);
		expect(getCreateServerCurrentStep(SLIDE.connect, null)).toBe(7);
	});

	it('skips backups for proxies but still asks how others connect', () => {
		const velocity = createProvider('velocity');
		expect(getCreateServerStepSlides(velocity)).toEqual([
			SLIDE.directory,
			SLIDE.provider,
			SLIDE.version,
			SLIDE.ram,
			SLIDE.autoRestart,
			SLIDE.connect,
			SLIDE.review,
		]);
		expect(getCreateServerNextSlide(SLIDE.autoRestart, velocity)).toBe(SLIDE.connect);
		expect(getCreateServerNextSlide(SLIDE.connect, velocity)).toBe(SLIDE.review);
		expect(getCreateServerPreviousSlide(SLIDE.review, velocity)).toBe(SLIDE.connect);
		expect(getCreateServerPreviousSlide(SLIDE.connect, velocity)).toBe(SLIDE.autoRestart);
		expect(getCreateServerCurrentStep(SLIDE.connect, velocity)).toBe(6);
	});
});

describe('createServerNeedsEula', () => {
	it('asks for the EULA unless the server is a proxy', () => {
		expect(createServerNeedsEula(createProvider('paper'))).toBe(true);
		expect(createServerNeedsEula(createProvider('vanilla'))).toBe(true);
		// A modpack has no provider until it installs.
		expect(createServerNeedsEula(null)).toBe(true);
		expect(createServerNeedsEula(createProvider('velocity'))).toBe(false);
		expect(createServerNeedsEula(createProvider('bungeecord'))).toBe(false);
	});
});

describe('parseCreateServerPreset', () => {
	it('preselects a wizard-selectable provider', () => {
		expect(parseCreateServerPreset({ provider: 'paper' })).toEqual({ source: 'software', provider: 'paper' });
		expect(parseCreateServerPreset({ provider: 'forge' })).toEqual({ source: 'software', provider: 'forge' });
		expect(parseCreateServerPreset({ provider: ' Velocity ', source: 'software' })).toEqual({
			source: 'software',
			provider: 'velocity',
		});
	});

	it('preselects modpacks', () => {
		expect(parseCreateServerPreset({ source: 'modpack' })).toEqual({ source: 'modpack' });
	});

	it('ignores detection-only providers, unknown sources, and junk', () => {
		expect(parseCreateServerPreset({ provider: 'neoforge' })).toBeNull();
		expect(parseCreateServerPreset({ provider: 'spigot' })).toBeNull();
		expect(parseCreateServerPreset({ provider: 'waterfall' })).toBeNull();
		expect(parseCreateServerPreset({ provider: 'paper', source: 'jar' })).toBeNull();
		expect(parseCreateServerPreset({ source: 'software' })).toBeNull();
		expect(parseCreateServerPreset(null)).toBeNull();
		expect(parseCreateServerPreset('paper')).toBeNull();
	});
});

describe('createServerRunsInstaller', () => {
	it('installs a Forge version picked from the list', () => {
		expect(createServerRunsInstaller(createProvider('forge'), '')).toBe(true);
	});

	it('copies a hand-picked jar, and never installs jar providers', () => {
		expect(createServerRunsInstaller(createProvider('forge'), '/srv/jars/forge-1.12.2.jar')).toBe(false);
		expect(createServerRunsInstaller(createProvider('fabric'), '')).toBe(false);
		expect(createServerRunsInstaller(null, '')).toBe(false);
	});
});

describe('isSameProviderChoice', () => {
	it('compares source and provider', () => {
		expect(isSameProviderChoice({ source: 'modpack' }, { source: 'modpack' })).toBe(true);
		expect(
			isSameProviderChoice({ source: 'software', provider: 'paper' }, { source: 'software', provider: 'paper' }),
		).toBe(true);
		expect(
			isSameProviderChoice({ source: 'software', provider: 'paper' }, { source: 'software', provider: 'folia' }),
		).toBe(false);
		expect(isSameProviderChoice({ source: 'software', provider: 'paper' }, { source: 'modpack' })).toBe(false);
		expect(isSameProviderChoice(null, { source: 'modpack' })).toBe(false);
	});
});
