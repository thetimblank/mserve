import { describe, expect, it } from 'vitest';
import type { DownloadedJar, JarVersionRow } from '@/lib/jar-download-service';
import { decideJarDownload } from './jar-reuse';

const row = (id: string, overrides: Partial<JarVersionRow> = {}): JarVersionRow => ({
	id,
	tab: 'plugin',
	providerId: 'paper',
	provider: 'Paper',
	providerDescription: '',
	version: '1.21.8',
	minecraftVersion: '1.21.8',
	stability: 'stable',
	...overrides,
});

const downloaded = (picked: JarVersionRow, path = 'C:\\tmp\\mserve\\jar-downloads\\paper.jar'): DownloadedJar => ({
	row: picked,
	provider: picked.providerId,
	version: picked.version,
	build: '60',
	path,
	sha: { sha256: 'abc' },
});

describe('decideJarDownload', () => {
	it('downloads when nothing was downloaded yet', () => {
		expect(decideJarDownload(row('paper-stable-1.21.8'), null, '')).toBe('download');
	});

	it('reuses the jar when the same row is picked again and the form still points at it', () => {
		const picked = row('paper-stable-1.21.8');
		const jar = downloaded(picked);
		expect(decideJarDownload(row('paper-stable-1.21.8'), jar, jar.path)).toBe('reuse');
	});

	it('ignores slash style and surrounding spaces when comparing paths', () => {
		const picked = row('paper-stable-1.21.8');
		const jar = downloaded(picked, 'C:\\tmp\\paper.jar');
		expect(decideJarDownload(picked, jar, ' C:/tmp/paper.jar ')).toBe('reuse');
	});

	it('replaces the jar when a different row is picked', () => {
		const jar = downloaded(row('paper-stable-1.21.8'));
		expect(decideJarDownload(row('paper-stable-1.21.7'), jar, jar.path)).toBe('replace');
	});

	it('replaces the jar when the same version belongs to another provider', () => {
		const jar = downloaded(row('x-1.21.8'));
		const other = row('x-1.21.8', { providerId: 'purpur', provider: 'Purpur' });
		expect(decideJarDownload(other, jar, jar.path)).toBe('replace');
	});

	it('replaces the jar when the form no longer points at it', () => {
		const picked = row('paper-stable-1.21.8');
		const jar = downloaded(picked);
		expect(decideJarDownload(picked, jar, 'D:/my-own.jar')).toBe('replace');
		expect(decideJarDownload(picked, jar, '')).toBe('replace');
	});
});
