// The release scripts, run the way the workflow runs them, on fake build output.
import { spawnSync } from 'node:child_process';
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';

const SCRIPTS = resolve(process.cwd(), 'scripts/release');
const REPO = 'owner/mserve';

let dir;
beforeEach(() => {
	dir = mkdtempSync(join(tmpdir(), 'mserve-release-'));
});
afterEach(() => {
	rmSync(dir, { recursive: true, force: true });
});

const run = (script, ...args) =>
	spawnSync(process.execPath, [join(SCRIPTS, script), ...args], { cwd: dir, encoding: 'utf8' });

const write = (name, content) => {
	const path = join(dir, name);
	mkdirSync(resolve(path, '..'), { recursive: true });
	writeFileSync(path, content);
	return path;
};
const read = (name) => readFileSync(join(dir, name), 'utf8');

const CHANGELOG = `# Changelog

Intro.

## 3.8.0

### New

- A "quoted" feature, déjà vu, ünïcode → ok, $HOME \`code\`.

### Improved

### Fixed

- A fix.

## 3.7.1 - 2026-12-10

- Older.
`;

describe('release-notes.mjs', () => {
	const notesFor = (tag, changelog = CHANGELOG) => {
		write('CHANGELOG.md', changelog);
		return run('release-notes.mjs', tag, 'out.md');
	};

	it('writes only that version, without empty groups, keeping every character', () => {
		expect(notesFor('v3.8.0').status).toBe(0);
		expect(read('out.md')).toBe(
			'### New\n\n- A "quoted" feature, déjà vu, ünïcode → ok, $HOME `code`.\n\n### Fixed\n\n- A fix.\n',
		);
	});

	it('gives a pre-release the section of its release', () => {
		expect(notesFor('v3.8.0-1').status).toBe(0);
		expect(read('out.md')).toContain('- A fix.');
	});

	it('reads CRLF files and headings with a date', () => {
		expect(notesFor('v3.7.1', CHANGELOG.replace(/\n/g, '\r\n')).status).toBe(0);
		expect(read('out.md')).toBe('- Older.\n');
	});

	it.each([
		['a version with no section', 'v3.9.0', CHANGELOG, /exactly one "## 3.9.0"/],
		['a section with no bullets', 'v3.8.0', '## 3.8.0\n\n### New\n', /no bullets/],
		['a section listed twice', 'v3.8.0', '## 3.8.0\n- a\n## 3.8.0\n- b\n', /found 2/],
		['a commented-out section', 'v3.8.0', '<!--\n## 3.8.0\n- a\n-->\n', /found 0/],
		['a worded pre-release, which MSI rejects', 'v3.8.0-pre.1', CHANGELOG, /numeric|number/],
		['a pre-release number MSI cannot hold', 'v3.8.0-70000', CHANGELOG, /65535/],
		['a tag that is not a version', 'vnext', CHANGELOG, /not a releasable version/],
	])('fails on %s', (_case, tag, changelog, message) => {
		const result = notesFor(tag, changelog);
		expect(result.status).toBe(1);
		expect(result.stderr).toMatch(message);
	});

	it('has a usable section for the newest version in the real changelog', () => {
		const changelog = resolve(process.cwd(), 'CHANGELOG.md');
		const [, newest] = /^## +(\S+)/m.exec(readFileSync(changelog, 'utf8'));
		const result = run('release-notes.mjs', `v${newest}`, 'out.md', changelog);
		expect(result.stderr).toBe('');
		expect(result.status).toBe(0);
	});
});

// The bundle files `tauri build` leaves, as the two build jobs see them.
const bundles = (version) => ({
	windows: [
		['windows-x86_64,windows-x86_64-nsis', 'nsis', '-setup.exe', `MSERVE_${version}_x64-setup.exe`],
		['windows-x86_64-msi', 'msi', '.msi', `MSERVE_${version}_x64_en-US.msi`],
	],
	linux: [
		['linux-x86_64,linux-x86_64-appimage', 'appimage', '.AppImage', `MSERVE_${version}_amd64.AppImage`],
		['linux-x86_64-deb', 'deb', '.deb', `MSERVE_${version}_amd64.deb`],
		['linux-x86_64-rpm', 'rpm', '.rpm', `MSERVE-${version}-1.x86_64.rpm`],
	],
});

const fragment = (platform, version, skip = () => false) => {
	const args = [`updater-${platform}.json`, `v${version}`, REPO];
	for (const [keys, folder, suffix, file] of bundles(version)[platform]) {
		if (!skip(file)) write(`bundle/${folder}/${file}`, 'installer');
		if (!skip(`${file}.sig`)) write(`bundle/${folder}/${file}.sig`, `signature of ${file}\n`);
		args.push('--entry', keys, `bundle/${folder}`, suffix);
	}
	return run('updater-fragment.mjs', ...args);
};

const manifest = (version, notes) => {
	write('notes.md', notes);
	return run('latest-json.mjs', 'latest.json', version, 'notes.md', 'updater-windows.json', 'updater-linux.json');
};

describe('updater-fragment.mjs and latest-json.mjs', () => {
	it.each(['3.8.0', '3.8.0-1'])('serve every key installed apps look up (%s)', (version) => {
		expect(fragment('windows', version).status).toBe(0);
		expect(fragment('linux', version).status).toBe(0);
		expect(manifest(version, '- Notes').status).toBe(0);
		const latest = JSON.parse(read('latest.json'));
		expect(latest.version).toBe(version);
		// 3.7.0 and older builds that can't tell how they were installed use the bare keys.
		const url = (key) => latest.platforms[key].url;
		const base = `https://github.com/${REPO}/releases/download/v${version}`;
		expect(url('windows-x86_64')).toBe(`${base}/MSERVE_${version}_x64-setup.exe`);
		expect(url('windows-x86_64-nsis')).toBe(url('windows-x86_64'));
		expect(url('windows-x86_64-msi')).toBe(`${base}/MSERVE_${version}_x64_en-US.msi`);
		expect(url('linux-x86_64')).toBe(`${base}/MSERVE_${version}_amd64.AppImage`);
		expect(url('linux-x86_64-appimage')).toBe(url('linux-x86_64'));
		expect(url('linux-x86_64-deb')).toBe(`${base}/MSERVE_${version}_amd64.deb`);
		expect(url('linux-x86_64-rpm')).toBe(`${base}/MSERVE-${version}-1.x86_64.rpm`);
		expect(latest.platforms['linux-x86_64-deb'].signature).toBe(`signature of MSERVE_${version}_amd64.deb`);
		expect(new Date(latest.pub_date).toISOString()).toBe(latest.pub_date);
	});

	it('carry quotes and non-ASCII notes through unchanged, with LF line endings', () => {
		fragment('windows', '3.8.0');
		fragment('linux', '3.8.0');
		expect(manifest('3.8.0', '### New\r\n\r\n- "Quoted" \\ déjà → ✓ \'single\'\r\n').status).toBe(0);
		expect(JSON.parse(read('latest.json')).notes).toBe('### New\n\n- "Quoted" \\ déjà → ✓ \'single\'');
	});

	it.each([
		['an installer', (name) => name.endsWith('.msi'), /Expected exactly one \*\.msi/],
		['a signature', (name) => name.endsWith('setup.exe.sig'), /Missing signature/],
	])('stop the build when %s is missing', (_case, skip, message) => {
		const result = fragment('windows', '3.8.0', skip);
		expect(result.status).toBe(1);
		expect(result.stderr).toMatch(message);
	});

	it('stop the build when a stale installer sits next to the new one', () => {
		write('bundle/deb/MSERVE_3.7.0_amd64.deb', 'old');
		expect(fragment('linux', '3.8.0').stderr).toMatch(/found: .*3\.7\.0.*3\.8\.0/);
	});

	it('refuse a manifest without one of the platforms', () => {
		fragment('windows', '3.8.0');
		write('updater-linux.json', '[]');
		const result = manifest('3.8.0', '- Notes');
		expect(result.status).toBe(1);
		expect(result.stderr).toMatch(/missing: linux-x86_64,/);
	});
});
