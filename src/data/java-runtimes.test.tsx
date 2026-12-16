import { describe, expect, it } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import type { JavaRuntimeDetectionResult, JavaRuntimeInfo } from '@/lib/java-runtime-service';
import { JavaRuntimesProvider, useJavaRuntimes } from './java-runtimes';

const detected = (major: number): JavaRuntimeDetectionResult => ({
	runtimes: [
		{ executablePath: `C:/jdk${major}/bin/java.exe`, majorVersion: major, version: `${major}.0.1`, source: 'managed' },
	],
	errors: [],
	scannedCandidates: 1,
});

type Scan = { resolve: (result: JavaRuntimeDetectionResult) => void; reject: (reason: string) => void };

/** Holds every `detect_java_runtimes` call open; `scans[n]` settles the nth one. */
const holdScans = () => {
	const scans: Scan[] = [];
	mockInvoke(
		'detect_java_runtimes',
		() => new Promise<JavaRuntimeDetectionResult>((resolve, reject) => scans.push({ resolve, reject })),
	);
	return scans;
};

const renderRuntimes = async () => {
	const { result } = renderHook(() => useJavaRuntimes(), { wrapper: JavaRuntimesProvider });
	await act(async () => {});
	return result;
};

const majors = (runtimes: JavaRuntimeInfo[]) => runtimes.map((runtime) => runtime.majorVersion);

describe('overlapping Java scans (BUG-050)', () => {
	it('keeps the newest scan when an older one finishes last', async () => {
		const scans = holdScans();
		const result = await renderRuntimes();
		await act(async () => void result.current.rescan());

		await act(async () => scans[1].resolve(detected(21)));
		await act(async () => scans[0].resolve(detected(17)));

		expect(majors(result.current.runtimes)).toEqual([21]);
		expect(result.current.isLoading).toBe(false);
	});

	it('ignores an older scan that fails or finishes while the newest one is running', async () => {
		const scans = holdScans();
		const result = await renderRuntimes();
		await act(async () => void result.current.rescan());

		await act(async () => scans[0].reject('old scan failed'));
		expect(result.current.isLoading).toBe(true);
		expect(result.current.error).toBeNull();

		await act(async () => scans[1].resolve(detected(21)));
		expect(majors(result.current.runtimes)).toEqual([21]);
		expect(result.current.error).toBeNull();
	});

	it('gives a caller that was already waiting the newest list', async () => {
		const scans = holdScans();
		const result = await renderRuntimes();
		const waiting = result.current.waitForRuntimes();
		await act(async () => void result.current.rescan());

		await act(async () => scans[0].resolve(detected(17)));
		await act(async () => scans[1].resolve(detected(21)));

		expect(majors(await waiting)).toEqual([21]);
	});
});

describe('waitForRuntimes after a failed scan (BUG-050)', () => {
	const scanCount = () => invokeMock.mock.calls.filter(([command]) => command === 'detect_java_runtimes').length;

	it('scans again, shared by simultaneous callers, and then keeps the result', async () => {
		const scans = holdScans();
		const result = await renderRuntimes();
		await act(async () => scans[0].reject('scan failed'));
		expect(result.current.error).toBe('scan failed');

		let waiting!: Promise<JavaRuntimeInfo[][]>;
		await act(async () => {
			waiting = Promise.all([result.current.waitForRuntimes(), result.current.waitForRuntimes()]);
		});
		expect(scanCount()).toBe(2);
		await act(async () => scans[1].resolve(detected(21)));

		expect((await waiting).map(majors)).toEqual([[21], [21]]);
		expect(result.current.error).toBeNull();
		await act(async () => void (await result.current.waitForRuntimes()));
		expect(scanCount()).toBe(2);
	});

	it('scans only once per call when detection keeps failing', async () => {
		mockInvoke('detect_java_runtimes', () => Promise.reject('scan failed'));
		const result = await renderRuntimes();
		expect(scanCount()).toBe(1);

		let runtimes!: JavaRuntimeInfo[];
		await act(async () => {
			runtimes = await result.current.waitForRuntimes();
		});

		expect(runtimes).toEqual([]);
		expect(scanCount()).toBe(2);
		expect(result.current.error).toBe('scan failed');
	});
});
