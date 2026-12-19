import { describe, expect, it } from 'vitest';
import {
	buildJavaRuntimeLabels,
	formatJavaArch,
	normalizeJavaVendor,
} from './java-runtime-labels';
import type { JavaRuntimeInfo } from './java-runtime-service';

const rt = (overrides: Partial<JavaRuntimeInfo> & { executablePath: string }): JavaRuntimeInfo => ({
	majorVersion: 21,
	version: '21.0.5',
	source: 'common_install_dir',
	arch: 'x64',
	vendor: 'Eclipse Adoptium',
	...overrides,
});

const labelsOf = (runtimes: JavaRuntimeInfo[]) => {
	const map = buildJavaRuntimeLabels(runtimes);
	return runtimes.map((runtime) => map.get(runtime.executablePath)!.label);
};

describe('buildJavaRuntimeLabels', () => {
	it('keeps a plain label when each major version appears once', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/jdk21/bin/java.exe', majorVersion: 21 }),
			rt({ executablePath: 'C:/jdk17/bin/java.exe', majorVersion: 17, version: '17.0.9' }),
		]);
		expect(labels).toEqual(['Java 21', 'Java 17']);
	});

	it('tells a 32-bit and a 64-bit runtime apart by architecture only', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/x86/java.exe', majorVersion: 8, version: '1.8.0_401', arch: 'x86' }),
			rt({ executablePath: 'C:/x64/java.exe', majorVersion: 8, version: '1.8.0_401', arch: 'x64' }),
		]);
		expect(labels).toEqual(['Java 8 · x86 (32-bit)', 'Java 8 · x64']);
	});

	it('moves on to the full version when the architecture is the same', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/a/bin/java.exe', majorVersion: 25, version: '25.0.1' }),
			rt({ executablePath: 'C:/b/bin/java.exe', majorVersion: 25, version: '25.0.2' }),
		]);
		expect(labels).toEqual(['Java 25 · x64 · 25.0.1', 'Java 25 · x64 · 25.0.2']);
	});

	it('uses the vendor when architecture and version match', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/a/bin/java.exe', majorVersion: 25, vendor: 'Eclipse Adoptium' }),
			rt({ executablePath: 'C:/b/bin/java.exe', majorVersion: 25, vendor: 'Oracle Corporation' }),
		]);
		expect(labels).toEqual(['Java 25 · x64 · 21.0.5 · Temurin', 'Java 25 · x64 · 21.0.5 · Oracle']);
	});

	it('uses the source when everything before it matches', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/a/bin/java.exe', source: 'managed' }),
			rt({ executablePath: 'C:/b/bin/java.exe', source: 'path' }),
			rt({ executablePath: 'C:/c/bin/java.exe', source: 'java_home' }),
		]);
		expect(labels).toEqual([
			'Java 21 · x64 · 21.0.5 · Temurin · Downloaded by mserve',
			'Java 21 · x64 · 21.0.5 · Temurin · PATH',
			'Java 21 · x64 · 21.0.5 · Temurin · JAVA_HOME',
		]);
	});

	it('falls back to the install folder, with more parents only when needed', () => {
		const same = labelsOf([
			rt({ executablePath: 'C:\\Java\\jdk-21.0.5\\bin\\java.exe' }),
			rt({ executablePath: 'D:\\Java\\jdk-21.0.5b\\bin\\java.exe' }),
		]);
		expect(same).toEqual([
			'Java 21 · x64 · 21.0.5 · Temurin · Installed · jdk-21.0.5',
			'Java 21 · x64 · 21.0.5 · Temurin · Installed · jdk-21.0.5b',
		]);

		const nested = labelsOf([
			rt({ executablePath: '/opt/one/jdk/bin/java' }),
			rt({ executablePath: '/opt/two/jdk/bin/java' }),
		]);
		expect(nested[0]).toMatch(/· one\/jdk$/);
		expect(nested[1]).toMatch(/· two\/jdk$/);
	});

	it('produces unique labels and only expands the groups that need it', () => {
		const runtimes = [
			rt({ executablePath: 'C:/a/bin/java.exe', majorVersion: 25, arch: 'x64' }),
			rt({ executablePath: 'C:/b/bin/java.exe', majorVersion: 25, arch: 'aarch64' }),
			rt({ executablePath: 'C:/c/bin/java.exe', majorVersion: 17, version: '17.0.9' }),
		];
		const labels = labelsOf(runtimes);
		expect(labels).toEqual(['Java 25 · x64', 'Java 25 · arm64', 'Java 17']);
		expect(new Set(labels).size).toBe(labels.length);
	});

	it('treats an unknown architecture and vendor as nothing to add', () => {
		const labels = labelsOf([
			rt({ executablePath: 'C:/a/bin/java.exe', arch: null, vendor: null, version: '21.0.1' }),
			rt({ executablePath: 'C:/b/bin/java.exe', arch: null, vendor: null, version: '21.0.2' }),
		]);
		expect(labels).toEqual(['Java 21 · 21.0.1', 'Java 21 · 21.0.2']);
	});

	it('always carries a tooltip with version, vendor, architecture and path', () => {
		const runtime = rt({ executablePath: 'C:/jdk/bin/java.exe' });
		const entry = buildJavaRuntimeLabels([runtime]).get(runtime.executablePath)!;
		expect(entry.label).toBe('Java 21');
		expect(entry.tooltip).toEqual([
			'Version: 21.0.5',
			'Vendor: Temurin',
			'Architecture: x64',
			'Path: C:/jdk/bin/java.exe',
		]);

		const bare = rt({ executablePath: '/x/bin/java', arch: null, vendor: undefined });
		expect(buildJavaRuntimeLabels([bare]).get('/x/bin/java')!.tooltip).toContain('Vendor: Unknown');
	});
});

describe('normalizeJavaVendor', () => {
	it.each([
		['Eclipse Adoptium', 'Temurin'],
		['Azul Systems, Inc.', 'Zulu'],
		['Oracle Corporation', 'Oracle'],
		['Microsoft', 'Microsoft'],
		['BellSoft', 'Liberica'],
		['Amazon.com Inc.', 'Corretto'],
		['SomeVendor', 'SomeVendor'],
	])('%s -> %s', (raw, expected) => {
		expect(normalizeJavaVendor(raw)).toBe(expected);
	});

	it('returns null for empty values', () => {
		expect(normalizeJavaVendor('  ')).toBeNull();
		expect(normalizeJavaVendor(null)).toBeNull();
	});
});

describe('formatJavaArch', () => {
	it('names the common architectures', () => {
		expect(formatJavaArch('x64')).toBe('x64');
		expect(formatJavaArch('x86')).toBe('x86 (32-bit)');
		expect(formatJavaArch('aarch64')).toBe('arm64');
		expect(formatJavaArch(null)).toBeNull();
	});
});
