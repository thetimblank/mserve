import { invoke } from '@tauri-apps/api/core';
import { chooseBestInstalledJava, type JavaRequirement } from './java-compatibility';

type JavaRuntimeSource = 'path' | 'java_home' | 'common_install_dir' | 'managed' | string;

export type JavaRuntimeInfo = {
	executablePath: string;
	majorVersion: number;
	version: string;
	source: JavaRuntimeSource;
	/** CPU architecture from the runtime's `release` file (`x64`, `x86`, `aarch64`, `arm`, …); null = unknown. */
	arch?: string | null;
	/** Raw `IMPLEMENTOR` from the runtime's `release` file (e.g. `Eclipse Adoptium`); null = unknown. */
	vendor?: string | null;
};

export type JavaRuntimeDetectionResult = {
	runtimes: JavaRuntimeInfo[];
	errors: string[];
	scannedCandidates: number;
};

const normalizeJavaExecutablePath = (value: string) => value.trim().replace(/\\/g, '/').toLowerCase();

export const findJavaRuntimeByExecutablePath = (
	executablePath: string | null | undefined,
	runtimes: JavaRuntimeInfo[],
) => {
	const trimmed = executablePath?.trim();
	if (!trimmed) return null;

	const normalized = normalizeJavaExecutablePath(trimmed);
	return (
		runtimes.find((runtime) => normalizeJavaExecutablePath(runtime.executablePath) === normalized) ?? null
	);
};

/** A 32-bit JVM can't reserve a multi-GB heap, so it is only a last resort. */
export const isJava32Bit = (runtime: JavaRuntimeInfo) => runtime.arch === 'x86' || runtime.arch === 'arm';

/** 0 = known 64-bit (or another non-32-bit arch), 1 = unknown, 2 = 32-bit. */
const archRank = (runtime: JavaRuntimeInfo) => (isJava32Bit(runtime) ? 2 : runtime.arch ? 0 : 1);

/** Newest major first; within a major, 64-bit before unknown before 32-bit, then by path. */
export const compareJavaRuntimes = (left: JavaRuntimeInfo, right: JavaRuntimeInfo) =>
	right.majorVersion - left.majorVersion ||
	archRank(left) - archRank(right) ||
	left.executablePath.localeCompare(right.executablePath);

export const resolveJavaRuntimeForRequirement = (
	runtimes: JavaRuntimeInfo[],
	requirement: JavaRequirement,
) => {
	const installedMajors = runtimes.map((runtime) => runtime.majorVersion);
	const bestInstalledMajor = chooseBestInstalledJava(installedMajors, requirement);
	if (!bestInstalledMajor) return null;

	const sameMajor = runtimes.filter((runtime) => runtime.majorVersion === bestInstalledMajor);
	return sameMajor.reduce<JavaRuntimeInfo | null>(
		(best, runtime) => (!best || archRank(runtime) < archRank(best) ? runtime : best),
		null,
	);
};

export const detectJavaRuntimes = () =>
	invoke<JavaRuntimeDetectionResult>('detect_java_runtimes').then((result) => ({
		runtimes: result.runtimes
			.map((runtime) => ({
				...runtime,
				executablePath: runtime.executablePath.trim(),
				version: runtime.version.trim(),
				source: runtime.source,
			}))
			.filter((runtime) => runtime.executablePath.length > 0)
			.sort(compareJavaRuntimes),
		errors: result.errors,
		scannedCandidates: Math.max(0, Number(result.scannedCandidates) || 0),
	}));

export type JavaDownloadProgressEvent = {
	majorVersion: number;
	downloadedBytes: number;
	totalBytes: number | null;
	progress: number;
	done: boolean;
};

/** Downloads + installs an Eclipse Temurin JRE for the given major and returns it. */
export const downloadJavaRuntime = (majorVersion: number) =>
	invoke<JavaRuntimeInfo>('download_java_runtime', { majorVersion });

/** Persists (or clears, with '') the per-server Java pin in mserve.json. */
export const setServerJavaInstallation = (directory: string, javaInstallation: string) =>
	invoke<void>('set_server_java_installation', {
		directory,
		javaInstallation: javaInstallation.trim() || null,
	});
