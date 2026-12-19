import type { JavaRuntimeInfo } from './java-runtime-service';

export type JavaRuntimeLabel = {
	/** What the picker shows, e.g. `Java 25 · x64 · Temurin`. Unique across the list. */
	label: string;
	/** Always-complete details (version, vendor, architecture, path), one per line. */
	tooltip: string[];
};

const SEPARATOR = ' · ';

/** `x64` / `x86 (32-bit)` / `arm64` for the architectures mserve names; anything else passes through. */
export const formatJavaArch = (arch: string | null | undefined): string | null => {
	const value = arch?.trim();
	if (!value) return null;
	switch (value.toLowerCase()) {
		case 'x64':
			return 'x64';
		case 'x86':
			return 'x86 (32-bit)';
		case 'aarch64':
		case 'arm64':
			return 'arm64';
		case 'arm':
			return 'arm (32-bit)';
		default:
			return value;
	}
};

/** Turns an `IMPLEMENTOR` string ("Eclipse Adoptium", "Azul Systems, Inc.") into the name people know. */
export const normalizeJavaVendor = (vendor: string | null | undefined): string | null => {
	const value = vendor?.trim();
	if (!value) return null;
	const lower = value.toLowerCase();
	if (lower.includes('adoptium') || lower.includes('temurin')) return 'Temurin';
	if (lower.includes('adoptopenjdk')) return 'AdoptOpenJDK';
	if (lower.includes('azul') || lower.includes('zulu')) return 'Zulu';
	if (lower.includes('microsoft')) return 'Microsoft';
	if (lower.includes('bellsoft') || lower.includes('liberica')) return 'Liberica';
	if (lower.includes('amazon') || lower.includes('corretto')) return 'Corretto';
	if (lower.includes('red hat')) return 'Red Hat';
	if (/\bibm\b/.test(lower) || lower.includes('semeru')) return 'Semeru';
	if (lower.includes('graalvm')) return 'GraalVM';
	if (lower.includes('jetbrains')) return 'JetBrains';
	if (lower.includes('alibaba') || lower.includes('dragonwell')) return 'Dragonwell';
	if (/\bsap\b/.test(lower)) return 'SapMachine';
	if (lower.includes('oracle')) return 'Oracle';
	return value;
};

const formatJavaSource = (source: string): string | null => {
	switch (source) {
		case 'managed':
			return 'Downloaded by mserve';
		case 'java_home':
			return 'JAVA_HOME';
		case 'path':
			return 'PATH';
		case 'common_install_dir':
			return 'Installed';
		default:
			return source.trim() || null;
	}
};

/** Path segments of the install folder: the executable's path without `java(.exe)` and its `bin` folder. */
const installFolderSegments = (executablePath: string): string[] => {
	const segments = executablePath.split(/[\\/]+/).filter(Boolean);
	segments.pop();
	if (segments[segments.length - 1]?.toLowerCase() === 'bin') segments.pop();
	return segments;
};

const tooltipFor = (runtime: JavaRuntimeInfo): string[] => [
	`Version: ${runtime.version.trim() || 'Unknown'}`,
	`Vendor: ${normalizeJavaVendor(runtime.vendor) ?? 'Unknown'}`,
	`Architecture: ${formatJavaArch(runtime.arch) ?? 'Unknown'}`,
	`Path: ${runtime.executablePath}`,
];

const isUnique = (labels: string[]) => new Set(labels).size === labels.length;

/**
 * Labels for a runtime picker. Runtimes are grouped by major version; a group with a
 * single entry is just `Java N`. In a larger group, differentiators are added to every
 * entry of that group in a fixed order (architecture, full version, vendor, source,
 * install folder) and stop as soon as all labels in the group are unique.
 * Returns a map keyed by `executablePath`.
 */
export const buildJavaRuntimeLabels = (runtimes: JavaRuntimeInfo[]): Map<string, JavaRuntimeLabel> => {
	const groups = new Map<number, JavaRuntimeInfo[]>();
	for (const runtime of runtimes) {
		const group = groups.get(runtime.majorVersion);
		if (group) group.push(runtime);
		else groups.set(runtime.majorVersion, [runtime]);
	}

	const result = new Map<string, JavaRuntimeLabel>();

	for (const [major, group] of groups) {
		const base = `Java ${major}`;
		const parts: string[][] = group.map(() => []);
		const render = () => parts.map((entry) => [base, ...entry].join(SEPARATOR));
		let labels = render();

		const steps: Array<(runtime: JavaRuntimeInfo) => string | null> = [
			(runtime) => formatJavaArch(runtime.arch),
			(runtime) => runtime.version.trim() || null,
			(runtime) => normalizeJavaVendor(runtime.vendor),
			(runtime) => formatJavaSource(runtime.source),
		];

		if (group.length > 1) {
			for (const step of steps) {
				if (isUnique(labels)) break;
				group.forEach((runtime, index) => {
					const value = step(runtime);
					if (value) parts[index].push(value);
				});
				labels = render();
			}

			// Last resort: the install folder, with more parent folders until it is unique.
			if (!isUnique(labels)) {
				const folders = group.map((runtime) => installFolderSegments(runtime.executablePath));
				const deepest = Math.max(...folders.map((segments) => segments.length));
				const withFolder = labels;
				for (let depth = 1; depth <= deepest; depth++) {
					labels = withFolder.map((label, index) => {
						const tail = folders[index].slice(-depth).join('/');
						return tail ? `${label}${SEPARATOR}${tail}` : label;
					});
					if (isUnique(labels)) break;
				}
			}
		}

		group.forEach((runtime, index) => {
			result.set(runtime.executablePath, { label: labels[index], tooltip: tooltipFor(runtime) });
		});
	}

	return result;
};
