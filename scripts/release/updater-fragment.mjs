// Writes one platform's part of latest.json: for each installer the release ships,
// the updater keys it answers to, its download URL and its minisign signature.
//
//   node scripts/release/updater-fragment.mjs <out.json> <tag> <repo> \
//     --entry "<key>[,<key>...]" <bundle dir> <file suffix> ...
//
// Every installer gets its own `{os}-{arch}-{installer}` key, because the updater plugin
// looks that key up first, so an MSI, .deb or .rpm install updates with its own format
// (with only `{os}-{arch}`, a .deb install was offered the AppImage and could never
// update, and an MSI install got a second, NSIS copy). The bare `{os}-{arch}` key stays
// as the fallback for builds that can't tell how they were installed.
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import { basename, join } from 'node:path';

const [out, tag, repo, ...rest] = process.argv.slice(2);
if (!out || !tag || !repo) {
	console.error('usage: updater-fragment.mjs <out.json> <tag> <repo> --entry <keys> <dir> <suffix> ...');
	process.exit(2);
}

const entries = [];
for (let i = 0; i < rest.length; i += 4) {
	if (rest[i] !== '--entry' || rest[i + 3] === undefined) {
		console.error(`Expected --entry <keys> <dir> <suffix>, got: ${rest.slice(i).join(' ')}`);
		process.exit(2);
	}
	const keys = rest[i + 1].split(',').map((key) => key.trim()).filter(Boolean);
	const dir = rest[i + 2];
	const suffix = rest[i + 3];

	const matches = existsSync(dir) ? readdirSync(dir).filter((name) => name.endsWith(suffix)) : [];
	if (matches.length !== 1) {
		console.error(`Expected exactly one *${suffix} in ${dir}, found: ${matches.join(', ') || 'none'}`);
		process.exit(1);
	}
	const file = join(dir, matches[0]);
	const sigPath = `${file}.sig`;
	if (!existsSync(sigPath)) {
		console.error(`Missing signature ${sigPath}. Was TAURI_SIGNING_PRIVATE_KEY set for the build?`);
		process.exit(1);
	}

	const signature = readFileSync(sigPath, 'utf8').trim();
	// GitHub replaces spaces in asset names with dots.
	const asset = basename(file).replaceAll(' ', '.');
	const url = `https://github.com/${repo}/releases/download/${tag}/${encodeURIComponent(asset)}`;
	for (const platform of keys) entries.push({ platform, signature, url, asset });
}

writeFileSync(out, `${JSON.stringify(entries, null, '\t')}\n`);
console.log(`Wrote ${entries.length} updater entries to ${out}:`);
for (const entry of entries) console.log(`  ${entry.platform} -> ${entry.asset}`);
