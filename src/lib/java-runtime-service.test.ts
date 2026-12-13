import { describe, expect, it } from 'vitest';
import { mockInvoke } from '@/test/tauri-mock';
import { resolveJavaRequirement } from './java-compatibility';
import {
	detectJavaRuntimes,
	resolveJavaRuntimeForRequirement,
	type JavaRuntimeInfo,
} from './java-runtime-service';

const X86_JAVA8 = 'C:\\Program Files (x86)\\Java\\jre1.8.0_401\\bin\\java.exe';
const X64_JAVA8 = 'C:\\Program Files\\Java\\jre1.8.0_401\\bin\\java.exe';

const rt = (path: string, arch: string | null, major = 8): JavaRuntimeInfo => ({
	executablePath: path,
	majorVersion: major,
	version: major === 8 ? '1.8.0_401' : `${major}.0.1`,
	source: 'common_install_dir',
	arch,
});

// Paper 1.12 needs Java 8, so Java 8 is the best installed major.
const java8Requirement = resolveJavaRequirement('paper', '1.12.2');

describe('resolveJavaRuntimeForRequirement', () => {
	it('prefers the 64-bit runtime over a 32-bit one of the same major', () => {
		// The x86 path sorts first, which is the order detection returns them in.
		const runtimes = [rt(X86_JAVA8, 'x86'), rt(X64_JAVA8, 'x64')];
		expect(resolveJavaRuntimeForRequirement(runtimes, java8Requirement)?.executablePath).toBe(X64_JAVA8);
	});

	it('prefers a runtime of unknown arch over a known 32-bit one', () => {
		const runtimes = [rt(X86_JAVA8, 'x86'), rt(X64_JAVA8, null)];
		expect(resolveJavaRuntimeForRequirement(runtimes, java8Requirement)?.executablePath).toBe(X64_JAVA8);
	});

	it('still falls back to a 32-bit runtime when it is the only one of that major', () => {
		const runtimes = [rt(X86_JAVA8, 'x86')];
		expect(resolveJavaRuntimeForRequirement(runtimes, java8Requirement)?.executablePath).toBe(X86_JAVA8);
	});
});

describe('detectJavaRuntimes', () => {
	it('orders a 64-bit runtime before a 32-bit one of the same major', async () => {
		mockInvoke('detect_java_runtimes', () => ({
			runtimes: [rt(X86_JAVA8, 'x86'), rt(X64_JAVA8, 'x64'), rt('C:/jdk21/bin/java.exe', 'x64', 21)],
			errors: [],
			scannedCandidates: 3,
		}));

		const { runtimes } = await detectJavaRuntimes();
		expect(runtimes.map((runtime) => runtime.executablePath)).toEqual([
			'C:/jdk21/bin/java.exe',
			X64_JAVA8,
			X86_JAVA8,
		]);
	});
});
