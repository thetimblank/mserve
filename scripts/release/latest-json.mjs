// Merges the per-platform fragments from updater-fragment.mjs into latest.json and fails
// if a key the installed apps look up is missing, so a release can never go out that some
// installs can't update from.
//
//   node scripts/release/latest-json.mjs <out.json> <version> <notes file> <fragment.json> ...
import { readFileSync, writeFileSync } from 'node:fs';

// Every key a published install looks up. The bare `{os}-{arch}` keys are what builds
// older than the per-installer keys (and builds that can't tell how they were installed)
// fall back to, so they must stay.
const REQUIRED_PLATFORMS = [
	'windows-x86_64',
	'windows-x86_64-nsis',
	'windows-x86_64-msi',
	'linux-x86_64',
	'linux-x86_64-appimage',
	'linux-x86_64-deb',
	'linux-x86_64-rpm',
];

const [out, version, notesFile, ...fragments] = process.argv.slice(2);
if (!out || !version || !notesFile || fragments.length === 0) {
	console.error('usage: latest-json.mjs <out.json> <version> <notes file> <fragment.json> ...');
	process.exit(2);
}

const platforms = {};
for (const fragment of fragments) {
	for (const { platform, signature, url } of JSON.parse(readFileSync(fragment, 'utf8'))) {
		if (platforms[platform]) {
			console.error(`Duplicate updater platform ${platform} (in ${fragment})`);
			process.exit(1);
		}
		if (!signature || !url) {
			console.error(`Updater platform ${platform} has no signature or URL (in ${fragment})`);
			process.exit(1);
		}
		platforms[platform] = { signature, url };
	}
}

const missing = REQUIRED_PLATFORMS.filter((platform) => !platforms[platform]);
if (missing.length > 0) {
	console.error(`latest.json would be missing: ${missing.join(', ')}`);
	process.exit(1);
}

// A body edited on GitHub comes back with CRLF line endings.
const body = readFileSync(notesFile, 'utf8').replace(/\r\n/g, '\n').trim();
const notes = body || 'See the release notes on GitHub.';
const manifest = { version, notes, pub_date: new Date().toISOString(), platforms };
writeFileSync(out, `${JSON.stringify(manifest, null, '\t')}\n`);
console.log(JSON.stringify({ ...manifest, notes: `${notes.length} chars` }, null, 2));
