import { afterEach, describe, expect, it, vi } from 'vitest';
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
});

describe('checkServerJarUpdate (forge)', () => {
	it('never offers an update, since Forge installs through its installer', async () => {
		const forge = createProvider('forge', { provider_version: '52.0.1', minecraft_version: '1.21.1' });
		const result = await checkServerJarUpdate(forge);
		expect(result.status).toBe('unsupported');
		expect(fetchRowsMock).not.toHaveBeenCalled();
	});
});
