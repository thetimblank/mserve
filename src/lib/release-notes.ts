/**
 * Release notes: the bundled CHANGELOG.md (so they work offline) and the notes of an
 * available update, which come from `latest.json` and are untrusted text.
 */
import changelog from '../../CHANGELOG.md?raw';

export type ReleaseNotesBlock =
	| { type: 'heading'; text: string }
	| { type: 'list'; items: string[] }
	| { type: 'text'; text: string };

export type VersionNotes = { version: string; notes: string };

/** `v3.8.0-1` and `3.8.0` are the same release as far as its notes go. */
export const toReleaseVersion = (version: string) => version.replace(/^v/, '').split(/[-+]/, 1)[0];

/** Negative when `a` is an older release than `b`, 0 when they are the same one. */
export const compareReleaseVersions = (a: string, b: string): number => {
	const left = toReleaseVersion(a).split('.').map(Number);
	const right = toReleaseVersion(b).split('.').map(Number);
	for (let index = 0; index < 3; index += 1) {
		const difference = (left[index] || 0) - (right[index] || 0);
		if (difference !== 0) return difference;
	}
	return 0;
};

/**
 * Headings, bullet lists and plain lines. Nothing else of Markdown or HTML is read, so
 * whatever a release body holds is shown as text. Releases before the changelog only say
 * "See release notes on GitHub.", which comes out as one line of text.
 */
export const parseReleaseNotes = (notes: string): ReleaseNotesBlock[] => {
	const blocks: ReleaseNotesBlock[] = [];
	const lines = notes.replace(/<!--[\s\S]*?-->/g, '').split(/\r?\n/);
	for (const line of lines) {
		const clean = line.replace(/\*\*|`/g, '').trim();
		if (!clean) continue;
		const heading = /^#{1,6}\s+(.*)$/.exec(clean);
		const bullet = /^[-*]\s+(.*)$/.exec(clean);
		const previous = blocks[blocks.length - 1];
		if (heading) blocks.push({ type: 'heading', text: heading[1] });
		else if (bullet && previous?.type === 'list') previous.items.push(bullet[1]);
		else if (bullet) blocks.push({ type: 'list', items: [bullet[1]] });
		else blocks.push({ type: 'text', text: clean });
	}
	return blocks;
};

/** The `## X.Y.Z` sections of a changelog, in file order (newest first). */
export const parseChangelog = (text: string): VersionNotes[] =>
	text
		.split(/^## +/m)
		.slice(1)
		.map((section) => {
			const [heading, ...body] = section.split(/\r?\n/);
			return { version: heading.trim().split(/\s+/)[0], notes: body.join('\n').trim() };
		});

const BUNDLED = parseChangelog(changelog);

/** The bundled notes of one version, or null when the changelog has none. */
export const getReleaseNotes = (version: string, sections: VersionNotes[] = BUNDLED): string | null =>
	sections.find((section) => section.version === toReleaseVersion(version))?.notes || null;

/**
 * The bundled notes of every release after `since`, up to and including `current`, newest
 * first. Someone who skipped a release still hears about it.
 */
export const getReleaseNotesBetween = (
	since: string,
	current: string,
	sections: VersionNotes[] = BUNDLED,
): VersionNotes[] =>
	sections
		.filter(
			(section) =>
				section.notes &&
				compareReleaseVersions(section.version, since) > 0 &&
				compareReleaseVersions(section.version, current) <= 0,
		)
		.sort((a, b) => compareReleaseVersions(b.version, a.version));
