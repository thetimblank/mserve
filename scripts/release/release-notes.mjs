// Writes a release's section of CHANGELOG.md to a file. The workflow uses it as the GitHub
// release body, which latest.json then ships as the notes installed apps show. A pre-release
// such as 3.8.0-1 uses the 3.8.0 section. Fails when there is nothing to publish.
//
//   node scripts/release/release-notes.mjs <tag or version> <out.md> [changelog file]
import { readFileSync, writeFileSync } from 'node:fs';

const fail = (message) => {
	console.error(message);
	process.exit(1);
};

const [tag, out, changelog = 'CHANGELOG.md'] = process.argv.slice(2);
if (!tag || !out) {
	console.error('usage: release-notes.mjs <tag or version> <out.md> [changelog file]');
	process.exit(2);
}

// The Windows MSI bundler only takes a number as a pre-release, so `-pre.1` or `-beta`
// would fail later, after the Linux build.
const match = /^v?(\d+\.\d+\.\d+)(?:-(\d+))?$/.exec(tag);
if (!match || Number(match[2] ?? 0) > 65535) {
	fail(`${tag} is not a releasable version. Use X.Y.Z, or X.Y.Z-N for a pre-release (N is a number up to 65535).`);
}
const version = match[1];

const text = readFileSync(changelog, 'utf8').replace(/\r\n?/g, '\n').replace(/<!--[\s\S]*?-->/g, '');
// `## 3.8.0`, optionally followed by a date or other text after a space.
const sections = text
	.split(/^## +/m)
	.slice(1)
	.filter((section) => section.split('\n', 1)[0].trim().split(/\s+/)[0] === version);
if (sections.length !== 1) {
	fail(`${changelog} needs exactly one "## ${version}" section, found ${sections.length}.`);
}

// Groups (`### New`) with no bullets are left out.
const notes = sections[0]
	.slice(sections[0].indexOf('\n') + 1)
	.split(/^(?=### )/m)
	.filter((group) => !group.startsWith('### ') || /^\s*[-*] +\S/m.test(group))
	.map((group) => group.trim())
	.filter(Boolean)
	.join('\n\n');
if (!/^\s*[-*] +\S/m.test(notes)) {
	fail(`The "## ${version}" section of ${changelog} has no bullets.`);
}

writeFileSync(out, `${notes}\n`);
console.log(`Release notes for ${tag} (the ${version} section):\n\n${notes}`);
