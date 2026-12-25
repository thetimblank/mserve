import { describe, expect, it } from 'vitest';
import {
	compareReleaseVersions,
	getReleaseNotes,
	getReleaseNotesBetween,
	parseChangelog,
	parseReleaseNotes,
} from './release-notes';

const SECTIONS = parseChangelog('# Changelog\r\n\r\n## 3.9.0\r\n- c\r\n## 3.8.1\r\n- b\r\n## 3.8.0\r\n\r\n### New\r\n- a\r\n');

describe('parseReleaseNotes', () => {
	it('reads groups and bullets', () => {
		expect(parseReleaseNotes('### New\n\n- **One** `thing`\n\n* Two\n\n### Fixed\n- Three')).toEqual([
			{ type: 'heading', text: 'New' },
			{ type: 'list', items: ['One thing', 'Two'] },
			{ type: 'heading', text: 'Fixed' },
			{ type: 'list', items: ['Three'] },
		]);
	});

	it('keeps notes that are not bullets, and drops comments', () => {
		expect(parseReleaseNotes('<!-- hidden -->\nSee release notes on GitHub.')).toEqual([
			{ type: 'text', text: 'See release notes on GitHub.' },
		]);
		expect(parseReleaseNotes('')).toEqual([]);
	});
});

describe('versions', () => {
	it('compares releases by number and ignores the pre-release part', () => {
		expect(compareReleaseVersions('3.10.0', '3.9.0')).toBeGreaterThan(0);
		expect(compareReleaseVersions('3.7.0', '3.8.0-1')).toBeLessThan(0);
		expect(compareReleaseVersions('v3.8.0-1', '3.8.0')).toBe(0);
	});

	it('finds the notes of a version and of a pre-release of it', () => {
		expect(getReleaseNotes('3.8.0-1', SECTIONS)).toBe('### New\n- a');
		expect(getReleaseNotes('3.7.0', SECTIONS)).toBeNull();
	});

	it('collects every release that was skipped, newest first, and none newer than the current one', () => {
		expect(getReleaseNotesBetween('3.7.0', '3.8.1', SECTIONS).map((entry) => entry.version)).toEqual([
			'3.8.1',
			'3.8.0',
		]);
		expect(getReleaseNotesBetween('3.9.0', '3.9.0', SECTIONS)).toEqual([]);
	});

	it('bundles the changelog, grouped under New, Improved and Fixed', () => {
		const headings = parseReleaseNotes(getReleaseNotes('3.8.0') ?? '')
			.filter((block) => block.type === 'heading')
			.map((block) => block.text);
		expect(headings).toEqual(['New', 'Improved', 'Fixed']);
	});
});
