import { type Provider, type ProviderName } from '@/lib/mserve-schema';
import { getProviderDescriptor, getProviderDisplayName, isProxyProvider } from '@/lib/server-provider';
import {
	fetchJarRows,
	resolveJarRow,
	type JarTab,
	type JarVersionRow,
} from '@/lib/jar-download-service';

/** What a server should be updated to: the picker row plus its resolved build. */
export type ServerUpdateTarget = {
	row: JarVersionRow;
	provider: Provider;
};

export type ServerUpdateCheck =
	| {
			status: 'update-available';
			currentLabel: string;
			latestLabel: string;
			/** True when the jump crosses a major Minecraft version (e.g. 1.21 → 1.22). */
			isMajorMcChange: boolean;
			target: ServerUpdateTarget;
	  }
	| { status: 'up-to-date'; currentLabel: string; latestLabel: string }
	| { status: 'unsupported'; reason: string };

type VersionParts = {
	/** The version family that matches a picker row's `version` (MC version for
	 *  plugin/vanilla, the proxy version for Velocity). */
	family: string;
	/** Numeric build number, or `null` when it's unknown or the provider has none. */
	build: number | null;
	/** What names the exact jar where a build number can't: vanilla's version, Fabric's loader. */
	exact?: string;
	/** `exact` is a loader version: it can be ordered, and belongs in the label. */
	loader?: boolean;
};

/** A Fabric loader version. Every release is `0.x`, which no Minecraft version is,
 *  so an old import's lost value never passes for one. */
const LOADER_VERSION = /^0(\.\d+)+$/;

/** A build number, or null unless the value is all digits. An imported server's
 *  `provider_version` can hold the jar's MC version (`26.2`) or be empty, and
 *  neither is a build. */
const parseBuildNumber = (value: string): number | null =>
	/^\d+$/.test(value) ? Number(value) : null;

/** Splits a provider's stored version into a comparable family + build. */
const parseVersionParts = (
	providerId: ProviderName | string,
	providerVersion: string,
	minecraftVersion: string,
): VersionParts => {
	const id = providerId.toString().trim().toLowerCase();
	const rawProviderVersion = providerVersion.trim();

	if (id === 'velocity') {
		// Velocity stores `<family>-<build>` (e.g. "3.3.0-SNAPSHOT-451").
		const match = rawProviderVersion.match(/^(.*)-(\d+)$/);
		if (match) {
			return { family: match[1], build: Number(match[2]) };
		}
		return { family: rawProviderVersion, build: null };
	}

	if (id === 'bungeecord') {
		// Rolling proxy: no Minecraft/family version, just an incrementing Jenkins
		// build number. A constant family lets same-family build comparison apply.
		return { family: 'latest', build: parseBuildNumber(rawProviderVersion) };
	}

	if (id === 'vanilla') {
		// Vanilla has no build; `provider_version` is just the channel kind.
		return { family: minecraftVersion.trim(), build: null, exact: minecraftVersion.trim() };
	}

	if (id === 'fabric') {
		return {
			family: minecraftVersion.trim(),
			build: null,
			exact: rawProviderVersion,
			loader: LOADER_VERSION.test(rawProviderVersion),
		};
	}

	// Paper, Folia and Purpur: `provider_version` is the numeric build, family is the MC version.
	return {
		family: minecraftVersion.trim(),
		build: parseBuildNumber(rawProviderVersion),
	};
};

/** Leading numeric dotted prefix of a version, e.g. "1.21.4" → [1,21,4]. */
const parseNumericVersion = (value: string): number[] | null => {
	const match = value.trim().match(/^\d+(?:\.\d+)*/);
	if (!match) return null;
	return match[0].split('.').map((part) => Number(part));
};

/** -1 / 0 / 1 comparing two version families, or null when not comparable. */
const compareVersionFamilies = (left: string, right: string): number | null => {
	const a = parseNumericVersion(left);
	const b = parseNumericVersion(right);
	if (!a || !b) return null;

	const length = Math.max(a.length, b.length);
	for (let index = 0; index < length; index += 1) {
		const x = a[index] ?? 0;
		const y = b[index] ?? 0;
		if (x !== y) return x < y ? -1 : 1;
	}
	return 0;
};

/** A major MC change = the first two numeric components differ (1.21.x → 1.22.x
 *  or 1.20 → 1.21). Proxies have no MC version, so they never count as major. */
const isMajorMinecraftChange = (
	providerId: ProviderName | string,
	currentFamily: string,
	latestFamily: string,
): boolean => {
	const proxyId = providerId.toString().trim().toLowerCase();
	if (proxyId === 'velocity' || proxyId === 'bungeecord') return false;
	if (currentFamily === latestFamily) return false;

	const current = parseNumericVersion(currentFamily);
	const latest = parseNumericVersion(latestFamily);
	// If either side is unparseable (e.g. a vanilla snapshot id) treat it as
	// major so the user is warned before a potentially breaking change.
	if (!current || !latest) return true;

	return (current[0] ?? 0) !== (latest[0] ?? 0) || (current[1] ?? 0) !== (latest[1] ?? 0);
};

const isStableRow = (row: JarVersionRow): boolean =>
	row.stability === 'stable' || row.stability === 'release';

const formatVersionLabel = (parts: VersionParts): string => {
	if (parts.build != null) return `${parts.family} (build ${parts.build})`;
	return parts.loader ? `${parts.family} (loader ${parts.exact})` : parts.family;
};

/** The version stored for a server, or `null` when none is recorded. */
export const getStoredVersionLabel = (provider: Provider): string | null => {
	const parts = parseVersionParts(provider.name, provider.provider_version, provider.minecraft_version);
	// Without a build a proxy's family can be a placeholder, so show what is stored.
	const label =
		!parts.family || (isProxyProvider(provider) && parts.build == null)
			? provider.provider_version.trim()
			: formatVersionLabel(parts);
	return label || null;
};

/**
 * Determines whether a newer build exists for a server's provider. Targets the
 * latest available build overall (which may cross Minecraft versions) — see the
 * provider catalog in {@link file://./server-provider.ts}. Reuses the existing
 * `list_provider_versions` / `resolve_provider_version` backend commands so no
 * new IPC surface is needed.
 *
 * Throws on network/backend failure; callers surface that as an error state.
 */
export const checkServerJarUpdate = async (provider: Provider): Promise<ServerUpdateCheck> => {
	const descriptor = getProviderDescriptor(provider.name);
	if (!descriptor) {
		return { status: 'unsupported', reason: 'This provider does not support update checks.' };
	}
	// Updating means re-running the installer (Forge), not swapping in a jar.
	if (descriptor.needs_installer) {
		return {
			status: 'unsupported',
			reason: `${getProviderDisplayName(descriptor.name)} updates need its installer, so mserve can't apply them yet.`,
		};
	}

	const tab: JarTab = descriptor.tab;
	const providerId = descriptor.name;
	const wantStable = provider.stable;
	const current = parseVersionParts(providerId, provider.provider_version, provider.minecraft_version);
	// A Velocity SNAPSHOT is listed as unstable, but the server can still be marked
	// stable: imports always are. Its own version then counts as part of the channel.
	const ownSnapshot = wantStable && current.family.endsWith('-SNAPSHOT') ? current.family : null;
	const rows = await fetchJarRows(tab, !wantStable || ownSnapshot !== null);

	const channelRows = rows.filter(
		(row) =>
			row.providerId === providerId &&
			(isStableRow(row) === wantStable || row.version === ownSnapshot),
	);
	if (channelRows.length === 0) {
		return { status: 'unsupported', reason: 'No published versions were found for this provider.' };
	}

	// The backend returns versions newest-first, so the latest is the head.
	const latestRow = channelRows[0];

	// Imported servers can have no recorded version; comparing '' against the
	// list would otherwise report a blank "up to date".
	if (!current.family) {
		return {
			status: 'unsupported',
			reason: "This server's current version is unknown, so updates can't be compared.",
		};
	}

	const { provider: resolvedTarget } = await resolveJarRow(latestRow);
	const latest: VersionParts = {
		...parseVersionParts(
			providerId,
			resolvedTarget.provider_version,
			resolvedTarget.minecraft_version,
		),
		family: latestRow.version,
	};

	const available = isUpdateAvailable(current, latest, channelRows);
	// The server may run the latest build already, or an old one, so neither
	// "update" nor "up to date" is true.
	if (available === null) {
		return {
			status: 'unsupported',
			reason: "This server's build is unknown or can't be compared with the latest one.",
		};
	}

	const currentLabel = formatVersionLabel(current);
	const latestLabel = formatVersionLabel(latest);

	if (!available) {
		return { status: 'up-to-date', currentLabel, latestLabel };
	}

	return {
		status: 'update-available',
		currentLabel,
		latestLabel,
		isMajorMcChange: isMajorMinecraftChange(providerId, current.family, latest.family),
		target: { row: latestRow, provider: resolvedTarget },
	};
};

/** Whether `latest` is newer than `current`, or `null` when they can't be compared. */
const isUpdateAvailable = (
	current: VersionParts,
	latest: VersionParts,
	channelRows: JarVersionRow[],
): boolean | null => {
	if (current.family === latest.family) {
		// Same family: only a higher build number counts as an update.
		if (latest.build != null && current.build != null) return latest.build > current.build;
		if (current.exact && current.exact === latest.exact) return false;
		// Loader versions can be ordered. Anything else without builds can't be.
		if (!current.loader || !latest.loader) return null;
		return compareVersionFamilies(latest.exact!, current.exact!) === 1 ? true : null;
	}

	const comparison = compareVersionFamilies(latest.family, current.family);
	if (comparison !== null && comparison !== 0) {
		// A server ahead of the newest listed version runs something the list lacks
		// (a snapshot), which can have newer builds of its own.
		return comparison > 0 ? true : null;
	}

	// Families differ but aren't numerically comparable (e.g. vanilla snapshots).
	// Fall back to list order: the current version sitting below the head means a
	// newer one exists. If it isn't in the channel at all, nothing can be said.
	return channelRows.some((row) => row.version === current.family) ? true : null;
};
