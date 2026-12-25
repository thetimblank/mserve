// Collects the licenses of everything a release ships into
// src/lib/third-party-licenses.json, which Settings > Open source licenses shows.
// Run it from the repo root after a dependency changes, and before a release:
//   node scripts/third-party-licenses.mjs
// It needs `npm ci` to have run, and cargo. It fails on a package it finds no text for.
import { execFileSync } from 'node:child_process';
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';

const OUTPUT = 'src/lib/third-party-licenses.json';
/** What releases are built for: other platforms' crates aren't in them. */
const TARGETS = ['x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu'];
/** Runs only while building, so nothing of it ships. */
const BUILD_ONLY = new Set(['@tailwindcss/vite']);
/** A devDependency whose CSS ends up in the app. */
const SHIPPED_DEV = ['tw-animate-css'];
/** Crates without a license text, and the crate of the same project that has it. */
const SAME_PROJECT = { 'alloc-stdlib': 'alloc-no-stdlib' };

const MIT_TERMS = `Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.`;

const mit = (holder) => `MIT License\n\nCopyright (c) ${holder}\n\n${MIT_TERMS}`;

const read = (file) => readFileSync(file, 'utf8');
const clean = (text) => text.replace(/^\uFEFF/, '').replace(/\r\n?/g, '\n').replace(/[ \t]+$/gm, '').trim();

/** The license texts in a package's folder. Where MIT is one of the choices, only that one. */
const textsIn = (directory, license) => {
	const files = readdirSync(directory, { withFileTypes: true })
		.filter((entry) => entry.isFile() && /^(licen[cs]e|copying|notice|unlicense)/i.test(entry.name))
		.map((entry) => entry.name)
		.sort();
	const mitFiles = files.filter((name) => /mit/i.test(name));
	const mitIsAChoice = /\bMIT\b/.test(license) && /\bOR\b|\//.test(license) && !/\bAND\b/.test(license);
	const chosen = mitIsAChoice && mitFiles.length > 0 ? mitFiles : files;
	return chosen.map((name) => clean(read(path.join(directory, name)))).filter(Boolean);
};

const npmPackages = () => {
	const { packages } = JSON.parse(read('package-lock.json'));
	const resolve = (from, name) => {
		for (let base = from; ; base = base.slice(0, Math.max(0, base.lastIndexOf('node_modules/') - 1))) {
			const candidate = `${base ? `${base}/` : ''}node_modules/${name}`;
			if (packages[candidate]) return candidate;
			if (!base) return undefined;
		}
	};
	const found = new Set();
	const queue = [...Object.keys(packages[''].dependencies), ...SHIPPED_DEV]
		.filter((name) => !BUILD_ONLY.has(name))
		.map((name) => resolve('', name));
	while (queue.length) {
		const location = queue.pop();
		if (!location || found.has(location)) continue;
		found.add(location);
		queue.push(...Object.keys(packages[location].dependencies ?? {}).map((name) => resolve(location, name)));
	}
	return [...found]
		.map((location) => {
			const name = location.slice(location.lastIndexOf('node_modules/') + 'node_modules/'.length);
			const manifest = JSON.parse(read(path.join(location, 'package.json')));
			const { version } = packages[location];
			const license = manifest.license ?? packages[location].license ?? '';
			const author = typeof manifest.author === 'string' ? manifest.author : manifest.author?.name;
			return {
				name,
				version,
				license,
				url: `https://www.npmjs.com/package/${name}/v/${version}`,
				holder: (author ?? `the ${name} authors`).replace(/\s*[<(].*$/, ''),
				texts: textsIn(location, license),
			};
		});
};

const cargoPackages = () => {
	const found = new Map();
	for (const target of TARGETS) {
		const metadata = JSON.parse(
			execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--filter-platform', target], {
				cwd: 'src-tauri',
				encoding: 'utf8',
				maxBuffer: 1 << 28,
			}),
		);
		const packages = new Map(metadata.packages.map((item) => [item.id, item]));
		const nodes = new Map(metadata.resolve.nodes.map((node) => [node.id, node]));
		const visited = new Set();
		const queue = [metadata.resolve.root];
		while (queue.length) {
			const id = queue.pop();
			if (visited.has(id)) continue;
			visited.add(id);
			for (const { pkg, dep_kinds: kinds } of nodes.get(id).deps) {
				if (kinds.some(({ kind }) => kind === null)) queue.push(pkg);
			}
		}
		visited.delete(metadata.resolve.root);
		for (const id of visited) found.set(id, packages.get(id));
	}
	return [...found.values()].map(({ name, version, license, authors, manifest_path: manifest, source }) => {
		const texts = textsIn(path.dirname(manifest), license ?? '');
		// A crate from a git repository keeps its license at the top of the checkout.
		if (!texts.length && source?.startsWith('git+')) {
			let directory = path.dirname(manifest);
			while (!texts.length && !existsSync(path.join(directory, '.git')) && path.dirname(directory) !== directory) {
				directory = path.dirname(directory);
				texts.push(...textsIn(directory, license ?? ''));
			}
		}
		return {
			name,
			version,
			license: license ?? '',
			url: source?.startsWith('git+')
				? source.slice('git+'.length).replace(/\?tag=([^#]+)#.*$/, '/tree/$1')
				: `https://crates.io/crates/${name}/${version}`,
			holder: authors.map((author) => author.replace(/\s*<.*$/, '')).join(', ') || `the ${name} authors`,
			texts,
		};
	});
};

/** Copied into the app or bundled with it without being a package. */
const EXTRAS = [
	{
		name: 'shadcn/ui',
		license: 'MIT',
		url: 'https://github.com/shadcn-ui/ui',
		texts: [mit('2023 shadcn')],
	},
	{
		name: 'React Bits (Dark Veil background)',
		license: 'MIT with the Commons Clause',
		url: 'https://github.com/DavidHDev/react-bits',
		texts: [clean(read('scripts/licenses/react-bits.txt'))],
	},
	{
		name: 'Rust standard library',
		license: 'MIT OR Apache-2.0',
		url: 'https://github.com/rust-lang/rust',
		texts: [mit('The Rust Project Contributors')],
	},
	{
		name: 'Microsoft WebView2 loader',
		license: 'BSD-3-Clause',
		url: 'https://www.nuget.org/packages/Microsoft.Web.WebView2',
		texts: [clean(read('scripts/licenses/webview2.txt'))],
	},
	{
		name: 'Satoshi font',
		license: 'ITF Free Font License',
		url: 'https://www.fontshare.com/licenses/itf-ffl',
		texts: [
			'Copyright 2017-2021 Indian Type Foundry. All rights reserved. Satoshi is a trademark of the Indian Type Foundry.\n\nUsed under the ITF Free Font License. The font may not be taken out of mserve and used or shared on its own: get it from https://www.fontshare.com/fonts/satoshi instead.',
		],
	},
	{
		name: 'Minecraft font by JDGraphics',
		license: 'Free for commercial use',
		url: '',
		texts: ['Copyright 2017 by Jacob Debono.\n\nFree for Commercial Use (the license stated in the font file).'],
	},
	{
		name: 'System libraries in the Linux AppImage (WebKitGTK, GTK, GLib and others)',
		license: 'Mostly LGPL-2.1-or-later',
		url: 'https://packages.ubuntu.com/',
		texts: [
			`Only the AppImage contains these. They are unchanged copies from Ubuntu, which publishes their source code and each one's own license at https://packages.ubuntu.com/. You may replace them: "--appimage-extract" unpacks the AppImage.\n\n${clean(read('scripts/licenses/lgpl-2.1.txt'))}`,
		],
	},
];

const packages = [...npmPackages(), ...cargoPackages()];

// Some packages name a license without including its text. MIT's names the copyright
// holder, so it is built from the author. The others here are the same for everyone;
// a license that isn't has to be added by hand.
const textFor = ({ name, license, holder }) => {
	if (SAME_PROJECT[name]) return packages.find((item) => item.name === SAME_PROJECT[name])?.texts[0];
	if (/\bMIT\b/.test(license)) return mit(holder);
	if (license === 'Unlicense') return clean(read('scripts/licenses/unlicense.txt'));
	if (license === 'MPL-2.0' || license === 'Apache-2.0') {
		return packages.find((item) => item.license === license && item.texts.length === 1)?.texts[0];
	}
	return undefined;
};
const missing = [];
for (const item of packages) {
	if (item.texts.length) continue;
	const text = textFor(item);
	if (text) item.texts = [text];
	else missing.push(`${item.name}@${item.version} (${item.license || 'no license'})`);
}
if (missing.length) {
	console.error(`No license text found for:\n  ${missing.join('\n  ')}`);
	process.exit(1);
}

const compare = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
const groups = new Map();
for (const { name, version = '', license, url, texts } of [...EXTRAS, ...packages]) {
	const text = texts.join('\n\n---\n\n');
	// The same text with other line breaks is the same license.
	const key = `${license}\n${text.replace(/\s+/g, ' ')}`;
	if (!groups.has(key)) groups.set(key, { license, text, packages: [] });
	const group = groups.get(key);
	if (!group.packages.some((item) => item.name === name && item.version === version)) {
		group.packages.push({ name, version, url });
	}
}
const result = [...groups.values()];
for (const group of result) {
	group.packages.sort((a, b) => compare(a.name, b.name) || compare(a.version, b.version));
}
result.sort((a, b) => compare(a.packages[0].name.toLowerCase(), b.packages[0].name.toLowerCase()) || compare(a.text, b.text));
writeFileSync(OUTPUT, `${JSON.stringify(result, null, '\t')}\n`);
console.log(`${OUTPUT}: ${packages.length + EXTRAS.length} packages, ${result.length} license texts`);
