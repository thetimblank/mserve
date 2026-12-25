import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { loadThirdPartyLicenses } from './third-party-licenses';

const OUTDATED = 'Run `node scripts/third-party-licenses.mjs` and commit the result.';

/** The names under `[dependencies]` and the per-platform dependency tables. */
const cargoDependencies = () =>
	readFileSync('src-tauri/Cargo.toml', 'utf8')
		.split(/^\[/m)
		.filter((table) => /^(target\..*\.)?dependencies\]/.test(table))
		.flatMap((table) => [...table.matchAll(/^([\w-]+)\s*=/gm)].map((match) => match[1]));

describe('third-party licenses', () => {
	it('list every dependency the app ships', async () => {
		const listed = new Set((await loadThirdPartyLicenses()).flatMap(({ packages }) => packages.map(({ name }) => name)));
		const npm = Object.keys(JSON.parse(readFileSync('package.json', 'utf8')).dependencies).filter(
			(name) => name !== '@tailwindcss/vite',
		);
		const cargo = cargoDependencies();
		expect(cargo).toContain('tauri');
		expect([...npm, ...cargo].filter((name) => !listed.has(name)), OUTDATED).toEqual([]);
	});

	it('have a text, and none is a license the app cannot be shipped with', async () => {
		for (const { license, text, packages } of await loadThirdPartyLicenses()) {
			expect(text.length, packages[0].name).toBeGreaterThan(50);
			// A license to choose from may offer the GPL; it must not be the only one.
			if (!/\bOR\b|\//.test(license)) expect(license, packages[0].name).not.toMatch(/(^|[^L])GPL/);
		}
	});
});
