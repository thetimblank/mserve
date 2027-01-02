import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { JarVersionRow } from './jar-download-service';
import { createProvider } from './server-provider';

// Mock the IPC-backed jar service so the version-comparison logic in
// checkServerJarUpdate can be exercised without the backend.
vi.mock('./jar-download-service', () => ({
	fetchJarRows: vi.fn(),
	resolveJarRow: vi.fn(),
}));

import { checkServerJarUpdate } from './server-update-service';
import { fetchJarRows, resolveJarRow } from './jar-download-service';

const fetchRowsMock = vi.mocked(fetchJarRows);
const resolveRowMock = vi.mocked(resolveJarRow);

const paperRow = (version: string): JarVersionRow => ({
	id: `paper-${version}`,
	tab: 'plugin',
	providerId: 'paper',
	provider: 'Paper',
	providerDescription: 'Paper',
	version,
	minecraftVersion: version,
	stability: 'stable',
});

const paperProvider = (build: string, mc: string) =>
	createProvider('paper', { provider_version: build, minecraft_version: mc, stable: true });

afterEach(() => {
	vi.clearAllMocks();
});

describe('checkServerJarUpdate (paper)', () => {
	it('flags a newer Minecraft version as an available major update', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('1.21.4'), paperRow('1.20.1')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('500', '1.21.4') } as never);

		const result = await checkServerJarUpdate(paperProvider('100', '1.20.1'));
		expect(result.status).toBe('update-available');
		if (result.status === 'update-available') {
			expect(result.isMajorMcChange).toBe(true);
		}
	});

	it('flags a higher build of the same version as a non-major update', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('1.20.1')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('200', '1.20.1') } as never);

		const result = await checkServerJarUpdate(paperProvider('100', '1.20.1'));
		expect(result.status).toBe('update-available');
		if (result.status === 'update-available') {
			expect(result.isMajorMcChange).toBe(false);
		}
	});

	it('reports up-to-date when on the latest build of the latest version', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('1.20.1')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('100', '1.20.1') } as never);

		const result = await checkServerJarUpdate(paperProvider('100', '1.20.1'));
		expect(result.status).toBe('up-to-date');
	});

	it('reports unsupported instead of up-to-date when the current version is unknown', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('1.21.4')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('500', '1.21.4') } as never);

		const result = await checkServerJarUpdate(paperProvider('', ''));
		expect(result.status).toBe('unsupported');
	});

	// BUG-019: import stores the jar's MC version as provider_version.
	it('does not read an imported MC version as a build number', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('26.2')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('48', '26.2') } as never);

		const result = await checkServerJarUpdate(paperProvider('26.2', '26.2'));
		expect(result.status).toBe('unsupported');
	});

	it('does not read an empty provider_version as build 0', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('26.2')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('48', '26.2') } as never);

		const result = await checkServerJarUpdate(paperProvider('', '26.2'));
		expect(result.status).toBe('unsupported');
	});

	it('still offers a newer Minecraft version to an import with no known build', async () => {
		fetchRowsMock.mockResolvedValue([paperRow('26.2'), paperRow('26.1')]);
		resolveRowMock.mockResolvedValue({ provider: paperProvider('48', '26.2') } as never);

		const result = await checkServerJarUpdate(paperProvider('26.1', '26.1'));
		expect(result.status).toBe('update-available');
	});

	it('reports unsupported when the channel has no rows', async () => {
		fetchRowsMock.mockResolvedValue([]);
		const result = await checkServerJarUpdate(paperProvider('100', '1.20.1'));
		expect(result.status).toBe('unsupported');
	});
});

describe('checkServerJarUpdate (bungeecord)', () => {
	const bungeeRow: JarVersionRow = {
		id: 'bungeecord-latest',
		tab: 'proxies',
		providerId: 'bungeecord',
		provider: 'BungeeCord',
		providerDescription: 'BungeeCord',
		version: 'latest',
		minecraftVersion: 'latest',
		stability: 'stable',
	};
	const bungee = (build: string) =>
		createProvider('bungeecord', { provider_version: build, minecraft_version: 'proxy', stable: true });

	it('does not read an empty provider_version as build 0', async () => {
		fetchRowsMock.mockResolvedValue([bungeeRow]);
		resolveRowMock.mockResolvedValue({ provider: bungee('1900') } as never);

		const result = await checkServerJarUpdate(bungee(''));
		expect(result.status).toBe('unsupported');
	});

	// BUG-054: the backend falls back to "latest" when the build lookup fails.
	it("can't compare when the latest build is unknown", async () => {
		fetchRowsMock.mockResolvedValue([bungeeRow]);
		resolveRowMock.mockResolvedValue({ provider: bungee('latest') } as never);

		expect((await checkServerJarUpdate(bungee('1900'))).status).toBe('unsupported');
		expect((await checkServerJarUpdate(bungee('latest'))).status).toBe('unsupported');
	});
});

describe('checkServerJarUpdate (velocity)', () => {
	const velocityRow = (version: string): JarVersionRow => ({
		id: `velocity-${version}`,
		tab: 'proxies',
		providerId: 'velocity',
		provider: 'Velocity',
		providerDescription: 'Velocity',
		version,
		minecraftVersion: 'proxy',
		stability: version.endsWith('-SNAPSHOT') ? 'unstable' : 'stable',
	});
	// Import marks every server stable.
	const velocity = (version: string) =>
		createProvider('velocity', { provider_version: version, minecraft_version: 'proxy', stable: true });
	/** Lists `versions` (newest first), leaving out snapshots unless asked for, like the backend. */
	const publish = (versions: string[], latestBuild: string) => {
		fetchRowsMock.mockImplementation(async (_tab, includeUnstable) =>
			versions.map(velocityRow).filter((row) => includeUnstable || row.stability === 'stable'),
		);
		resolveRowMock.mockImplementation(
			async (row) => ({ provider: velocity(`${row.version}-${latestBuild}`) }) as never,
		);
	};

	// BUG-053: import used to store only the numeric part of the version.
	it("can't compare an import whose snapshot and build were lost", async () => {
		publish(['3.4.0-SNAPSHOT', '3.3.0'], '520');
		expect((await checkServerJarUpdate(velocity('3.4.0'))).status).toBe('unsupported');

		publish(['3.4.0'], '566');
		expect((await checkServerJarUpdate(velocity('3.4.0'))).status).toBe('unsupported');
	});

	it('offers a newer build of the snapshot an import runs', async () => {
		publish(['3.4.0-SNAPSHOT', '3.3.0'], '520');

		const result = await checkServerJarUpdate(velocity('3.4.0-SNAPSHOT-500'));
		expect(result).toMatchObject({
			status: 'update-available',
			currentLabel: '3.4.0-SNAPSHOT (build 500)',
			latestLabel: '3.4.0-SNAPSHOT (build 520)',
		});
		expect((await checkServerJarUpdate(velocity('3.4.0-SNAPSHOT-520'))).status).toBe('up-to-date');
	});

	it('offers the release to a server on its snapshot, and never another snapshot', async () => {
		publish(['3.5.0-SNAPSHOT', '3.4.0', '3.4.0-SNAPSHOT'], '566');

		const result = await checkServerJarUpdate(velocity('3.4.0-SNAPSHOT-563'));
		expect(result).toMatchObject({ status: 'update-available', latestLabel: '3.4.0 (build 566)' });
	});
});

describe('checkServerJarUpdate (fabric)', () => {
	const fabric = (loader: string, mc = '1.21.4') =>
		createProvider('fabric', { provider_version: loader, minecraft_version: mc, stable: true });

	beforeEach(() => {
		fetchRowsMock.mockResolvedValue([{ ...paperRow('1.21.4'), tab: 'modded', providerId: 'fabric' }]);
		resolveRowMock.mockResolvedValue({ provider: fabric('0.16.10') } as never);
	});

	// BUG-132: an older loader is an update.
	it('offers a newer loader on the same Minecraft version', async () => {
		expect(await checkServerJarUpdate(fabric('0.15.0'))).toMatchObject({
			status: 'update-available',
			currentLabel: '1.21.4 (loader 0.15.0)',
			latestLabel: '1.21.4 (loader 0.16.10)',
		});
	});

	// BUG-054: a loader version is not a build number.
	it("can't compare a loader that is ahead, unknown or lost", async () => {
		expect((await checkServerJarUpdate(fabric('0.17.0'))).status).toBe('unsupported');
		expect((await checkServerJarUpdate(fabric(''))).status).toBe('unsupported');
		// An import used to store the jar's MC version instead of the loader.
		expect((await checkServerJarUpdate(fabric('1.21.4'))).status).toBe('unsupported');
	});

	it('is up to date on exactly the latest loader version', async () => {
		expect((await checkServerJarUpdate(fabric('0.16.10'))).status).toBe('up-to-date');
	});

	it('still offers a newer Minecraft version', async () => {
		expect((await checkServerJarUpdate(fabric('0.15.0', '1.20.1'))).status).toBe('update-available');
	});
});

describe('checkServerJarUpdate (vanilla)', () => {
	const vanilla = (mc: string) =>
		createProvider('vanilla', { provider_version: 'release', minecraft_version: mc, stable: true });

	it('needs only the version, since vanilla has no builds', async () => {
		const row = (version: string): JarVersionRow => ({
			...paperRow(version),
			tab: 'vanilla',
			providerId: 'vanilla',
			stability: 'release',
		});
		fetchRowsMock.mockResolvedValue([row('1.21.4'), row('1.20.1')]);
		resolveRowMock.mockResolvedValue({ provider: vanilla('1.21.4') } as never);

		expect((await checkServerJarUpdate(vanilla('1.21.4'))).status).toBe('up-to-date');
		expect((await checkServerJarUpdate(vanilla('1.20.1'))).status).toBe('update-available');
	});
});

describe('checkServerJarUpdate (forge)', () => {
	it('never offers an update, since Forge installs through its installer', async () => {
		const forge = createProvider('forge', { provider_version: '52.0.1', minecraft_version: '1.21.1' });
		const result = await checkServerJarUpdate(forge);
		expect(result.status).toBe('unsupported');
		expect(fetchRowsMock).not.toHaveBeenCalled();
	});
});
