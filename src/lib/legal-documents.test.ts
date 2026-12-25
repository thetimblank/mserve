import { readdirSync, readFileSync } from 'node:fs';
import path from 'node:path';
import { describe, expect, it } from 'vitest';
import { PRIVACY_POLICY, TERMS_OF_SERVICE, parseLegalDocument } from './legal-documents';

describe('parseLegalDocument', () => {
	it('reads headings, lists, paragraphs and inline marks, and leaves the title out', () => {
		expect(parseLegalDocument('# Title\r\n\r\n## One\r\n\r\nSee **this** `file`.\r\n\r\n- a\r\n- [b](https://b.example)\r\n### Two')).toEqual([
			{ type: 'heading', level: 2, content: [{ type: 'text', text: 'One' }] },
			{
				type: 'paragraph',
				content: [
					{ type: 'text', text: 'See ' },
					{ type: 'strong', text: 'this' },
					{ type: 'text', text: ' ' },
					{ type: 'code', text: 'file' },
					{ type: 'text', text: '.' },
				],
			},
			{
				type: 'list',
				items: [[{ type: 'text', text: 'a' }], [{ type: 'link', text: 'b', href: 'https://b.example' }]],
			},
			{ type: 'heading', level: 3, content: [{ type: 'text', text: 'Two' }] },
		]);
	});
});

describe.each([
	['PRIVACY.md', PRIVACY_POLICY],
	['TERMS.md', TERMS_OF_SERVICE],
])('%s', (_name, markdown) => {
	it('has a date and a version, and uses only the Markdown the app can show', () => {
		expect(markdown).toMatch(/^Last updated: \w+ \d{1,2}, \d{4} \(version \d+\.\d+\)$/m);
		expect(markdown).not.toContain('—');

		const shown = parseLegalDocument(markdown)
			.flatMap((block) => (block.type === 'list' ? block.items.flat() : block.content))
			.map((part) => part.text)
			.join('\n');
		expect(shown).not.toMatch(/\*\*|`|\]\(|^\s*(#|\||\d+\. )/m);
	});

	it('links only to web pages and to the other document', () => {
		const links = [...markdown.matchAll(/\]\(([^)]+)\)/g)].map((match) => match[1]);
		expect(links.filter((href) => !/^https:\/\/|^(PRIVACY|TERMS)\.md$/.test(href))).toEqual([]);
	});
});

/** Hosts the app or its backend contacts -> the words in PRIVACY.md that cover them. */
const CONTACTED_HOSTS: Record<string, string> = {
	'github.com': 'GitHub: updates to mserve',
	'piston-meta.mojang.com': 'Server software: Mojang',
	'fill.papermc.io': 'PaperMC',
	'api.purpurmc.org': 'Purpur',
	'ci.md-5.net': 'BungeeCord',
	'meta.fabricmc.net': 'Fabric',
	'files.minecraftforge.net': 'Forge',
	'maven.minecraftforge.net': 'Forge',
	'maven.neoforged.net': 'NeoForge',
	'api.modrinth.com': 'Modrinth: plugins',
	'cdn.modrinth.com': 'Modrinth: plugins',
	'api.minecraftservices.com': 'Mojang and Microsoft: player names',
	'api.adoptium.net': 'Eclipse Adoptium',
	'api.ipify.org': 'ipify',
	'api.playit.gg': 'playit.gg: tunnels',
	'*.sentry.io': 'Sentry',
};

/** Hosts that only open in the browser, or that nothing connects to. */
const LINK_ONLY_HOSTS = new Set([
	'aka.ms',
	'discord.gg',
	'learn.microsoft.com',
	'modrinth.com',
	'playit.gg',
	'www.att.com',
	'www.oracle.com',
	'www.spectrum.net',
	'www.verizon.com',
	'www.xfinity.com',
	// The input placeholder of a download URL, the JSON schema id and XML namespaces.
	'example.com',
	'schema.tauri.app',
	'www.w3.org',
	// The app itself.
	'ipc.localhost',
	'localhost',
	'127.0.0.1',
]);

const ROOT = process.cwd();
const TEST_FILE = /\.test\.tsx?$|_tests?(\.rs|[\\/])|[\\/](tests?|test_support|test_http|testkit)(\.rs$|[\\/])/;

const sourceFiles = (directory: string) =>
	readdirSync(path.join(ROOT, directory), { recursive: true, encoding: 'utf8' })
		.map((file) => path.join(directory, file))
		.filter((file) => /\.(ts|tsx|rs)$/.test(file) && !TEST_FILE.test(file));

const hostsIn = (file: string): string[] => {
	const source = readFileSync(path.join(ROOT, file), 'utf8')
		// Rust unit tests sit at the end of their file.
		.split(/^#\[cfg\(test\)\]\r?\nmod \w+ \{/m)[0]
		.replace(/^\s*\/\/.*$/gm, '');
	return [...source.matchAll(/https?:\/\/([a-z0-9*][a-z0-9.*-]*)/gi)].map((match) => match[1].toLowerCase());
};

describe('hosts in the source code', () => {
	const hosts = new Set(
		[...sourceFiles('src'), ...sourceFiles('src-tauri/src'), 'src-tauri/tauri.conf.json'].flatMap(hostsIn),
	);

	it('finds the hosts it is meant to check', () => {
		expect([...Object.keys(CONTACTED_HOSTS)].filter((host) => !hosts.has(host))).toEqual([]);
	});

	it('are all covered by the privacy policy', () => {
		// A new host here: describe it in PRIVACY.md, then add it to CONTACTED_HOSTS, or to
		// LINK_ONLY_HOSTS when it only opens in the browser.
		expect([...hosts].filter((host) => !(host in CONTACTED_HOSTS) && !LINK_ONLY_HOSTS.has(host))).toEqual([]);
	});

	it.each(Object.entries(CONTACTED_HOSTS))('%s is described as "%s"', (_host, words) => {
		expect(PRIVACY_POLICY).toContain(words);
	});
});
