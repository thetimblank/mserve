import { describe, expect, it, vi } from 'vitest';
import { invokeMock } from '@/test/tauri-mock';
import { createProvider } from '@/lib/server-provider';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';
import {
	cancelBootRecovery,
	createStartRecovery,
	noteRecoveryOnline,
	noteRecoveryOutput,
	recoverFromBootCrash,
	type RecoveryEnvironment,
} from './server-start-recovery';

const runtime = (majorVersion: number): JavaRuntimeInfo =>
	({ executablePath: `C:/jdk${majorVersion}/bin/java.exe`, majorVersion, version: `${majorVersion}`, source: 'path' }) as JavaRuntimeInfo;

const server = (over: { java_installation?: string; custom_flags?: string[] } = {}) => ({
	id: 'srv',
	directory: 'C:/servers/srv',
	provider: createProvider('paper', { minecraft_version: '1.21', provider_version: '1' }),
	java_installation: '',
	custom_flags: ['--nogui'],
	...over,
});

const env = ({
	runtimes = [runtime(21), runtime(25)],
	...over
}: Partial<RecoveryEnvironment> & { runtimes?: JavaRuntimeInfo[] } = {}): RecoveryEnvironment => ({
	globalDefault: '',
	waitForRuntimes: vi.fn(async () => runtimes),
	ensureJava: vi.fn(async () => null),
	updateServer: vi.fn(),
	report: vi.fn(),
	...over,
});

describe('server start recovery', () => {
	it('strips an unsupported bare nogui once and retries with the same Java', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const target = server({ custom_flags: ['nogui'] });
		const environment = env();
		noteRecoveryOutput(recovery, target, 'Unrecognized option: nogui');

		const first = await recoverFromBootCrash(recovery, target, environment);
		expect(first).toEqual({ kind: 'retry', executablePath: 'C:/jdk21/bin/java.exe' });
		expect(invokeMock).toHaveBeenCalledWith('set_server_custom_flags', {
			directory: 'C:/servers/srv',
			customFlags: [],
		});
		expect(environment.updateServer).toHaveBeenCalledWith('srv', { custom_flags: [] });

		noteRecoveryOutput(recovery, target, 'Unrecognized option: nogui');
		expect(await recoverFromBootCrash(recovery, target, environment)).toEqual({ kind: 'none' });
	});

	it('retries an unsupported --nogui as bare nogui first, then drops it if that fails too', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const environment = env();
		const target = server({ custom_flags: ['-Dfoo=1', '--nogui', '--port', '25566'] });
		noteRecoveryOutput(recovery, target, 'SEVERE: nogui is not a recognized option');

		const first = await recoverFromBootCrash(recovery, target, environment);
		expect(first).toEqual({ kind: 'retry', executablePath: 'C:/jdk21/bin/java.exe' });
		const bareFlags = ['-Dfoo=1', 'nogui', '--port', '25566'];
		expect(invokeMock).toHaveBeenLastCalledWith('set_server_custom_flags', {
			directory: 'C:/servers/srv',
			customFlags: bareFlags,
		});
		expect(environment.updateServer).toHaveBeenLastCalledWith('srv', { custom_flags: bareFlags });

		const bareTarget = server({ custom_flags: bareFlags });
		noteRecoveryOutput(recovery, bareTarget, 'SEVERE: nogui is not a recognized option');
		const second = await recoverFromBootCrash(recovery, bareTarget, environment);
		expect(second).toEqual({ kind: 'retry', executablePath: 'C:/jdk21/bin/java.exe' });
		const strippedFlags = ['-Dfoo=1', '--port', '25566'];
		expect(invokeMock).toHaveBeenLastCalledWith('set_server_custom_flags', {
			directory: 'C:/servers/srv',
			customFlags: strippedFlags,
		});
		expect(environment.updateServer).toHaveBeenLastCalledWith('srv', { custom_flags: strippedFlags });

		const strippedTarget = server({ custom_flags: strippedFlags });
		noteRecoveryOutput(recovery, strippedTarget, 'SEVERE: nogui is not a recognized option');
		expect(await recoverFromBootCrash(recovery, strippedTarget, environment)).toEqual({ kind: 'none' });
	});

	it('tries bare nogui at most once even if the server still lists --nogui', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const environment = env();
		// Stale server data: the retry is judged against the old `--nogui` flags.
		const target = server();
		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');
		expect((await recoverFromBootCrash(recovery, target, environment)).kind).toBe('retry');
		expect(environment.updateServer).toHaveBeenLastCalledWith('srv', { custom_flags: ['nogui'] });

		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');
		expect((await recoverFromBootCrash(recovery, target, environment)).kind).toBe('retry');
		expect(environment.updateServer).toHaveBeenLastCalledWith('srv', { custom_flags: [] });

		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');
		expect(await recoverFromBootCrash(recovery, target, environment)).toEqual({ kind: 'none' });
		expect(environment.updateServer).toHaveBeenCalledTimes(2);
	});

	it('steps down to the next installed Java and pins it once the server comes up', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const target = server({ custom_flags: [] });
		noteRecoveryOutput(recovery, target, 'java.lang.UnsupportedClassVersionError: class file version 69.0');

		const outcome = await recoverFromBootCrash(recovery, target, env());
		expect(outcome).toEqual({ kind: 'retry', executablePath: 'C:/jdk25/bin/java.exe' });
		expect(noteRecoveryOnline(recovery, target)).toBe('C:/jdk25/bin/java.exe');
	});

	it('offers the download once when no installed Java is left, then gives up', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const target = server({ custom_flags: [] });
		const environment = env({ runtimes: [runtime(21)] });
		noteRecoveryOutput(recovery, target, 'java.lang.UnsupportedClassVersionError: class file version 69.0');

		const outcome = await recoverFromBootCrash(recovery, target, environment);
		expect(environment.ensureJava).toHaveBeenCalledTimes(1);
		expect(outcome.kind).toBe('failed');
	});

	it('assumes the Java a caller would resolve when nobody recorded the start', async () => {
		const recovery = createStartRecovery();
		const target = server({ custom_flags: [] });
		noteRecoveryOutput(recovery, target, 'java.lang.UnsupportedClassVersionError: class file version 69.0');

		const outcome = await recoverFromBootCrash(recovery, target, env());
		expect(outcome).toEqual({ kind: 'retry', executablePath: 'C:/jdk25/bin/java.exe' });
	});

	it('explains why it cannot retry without nogui when no Java resolves, and keeps the step', async () => {
		const recovery = createStartRecovery();
		const target = server();
		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');

		const outcome = await recoverFromBootCrash(recovery, target, env({ runtimes: [] }));
		expect(outcome).toEqual({ kind: 'failed', message: expect.stringMatching(/'--nogui'.*Java/) });
		expect(invokeMock).not.toHaveBeenCalledWith('set_server_custom_flags', expect.anything());

		// Still available once a Java is found.
		expect(await recoverFromBootCrash(recovery, target, env())).toEqual({
			kind: 'retry',
			executablePath: 'C:/jdk21/bin/java.exe',
		});
		expect(invokeMock).toHaveBeenCalledWith('set_server_custom_flags', {
			directory: 'C:/servers/srv',
			customFlags: ['nogui'],
		});
	});

	it('does nothing more once cancelled while waiting for the Java scan', async () => {
		const recovery = createStartRecovery();
		const target = server();
		let finishScan!: (runtimes: JavaRuntimeInfo[]) => void;
		const environment = env({
			waitForRuntimes: () => new Promise((resolve) => (finishScan = resolve)),
		});
		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');

		const outcome = recoverFromBootCrash(recovery, target, environment);
		expect(cancelBootRecovery('srv')).toBe(true);
		finishScan([runtime(21)]);

		expect(await outcome).toEqual({ kind: 'cancelled' });
		expect(invokeMock).not.toHaveBeenCalledWith('set_server_custom_flags', expect.anything());
		expect(cancelBootRecovery('srv')).toBe(false);
	});

	it('never steps down a pinned Java', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const target = server({ custom_flags: [], java_installation: 'C:/jdk21/bin/java.exe' });
		noteRecoveryOutput(recovery, target, 'java.lang.UnsupportedClassVersionError: class file version 69.0');
		expect(await recoverFromBootCrash(recovery, target, env())).toEqual({ kind: 'none' });
	});

	it('leaves a server that came up alone', async () => {
		const recovery = createStartRecovery('C:/jdk21/bin/java.exe', 21);
		const target = server();
		noteRecoveryOnline(recovery, target);
		noteRecoveryOutput(recovery, target, 'Unrecognized option: --nogui');
		expect(await recoverFromBootCrash(recovery, target, env())).toEqual({ kind: 'none' });
	});
});
