import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { toast } from 'sonner';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';
import type { ModrinthVersion } from '@/lib/modrinth-service';
import { createProvider } from '@/lib/server-provider';
import { CreateServerProvider, useCreateServer } from './CreateServerContext';
import type { PathValidationResult } from './create-server-form';

vi.mock('sonner', () => ({
	toast: {
		error: vi.fn(),
		success: vi.fn(),
		promise: vi.fn((promise: Promise<unknown>) => ({ unwrap: () => promise })),
	},
}));

const addServer = vi.fn(() => 'server-1');
vi.mock('@/data/servers', () => ({ useServers: () => ({ servers: [], addServer }) }));
vi.mock('@/data/user', () => ({
	useUser: () => ({
		user: { servers_root_path: 'C:/servers', java_installation_default: '' },
		updateUserField: vi.fn(),
	}),
}));
// The list from render stays empty, as it is while the startup scan runs.
const waitForRuntimes = vi.hoisted(() => vi.fn(async (): Promise<JavaRuntimeInfo[]> => []));
vi.mock('@/data/java-runtimes', () => ({ useJavaRuntimes: () => ({ runtimes: [], waitForRuntimes }) }));
vi.mock('@/hooks/use-storage-recommendation', () => ({
	useStorageRecommendation: () => ({ recommendation: null }),
}));

const wrapper = ({ children }: { children: React.ReactNode }) => (
	<MemoryRouter>
		<CreateServerProvider>{children}</CreateServerProvider>
	</MemoryRouter>
);

const deferred = <T,>() => {
	let resolve!: (value: T) => void;
	const promise = new Promise<T>((res) => {
		resolve = res;
	});
	return { promise, resolve };
};

describe('createServer', () => {
	beforeEach(() => {
		addServer.mockClear();
		vi.mocked(toast.promise).mockClear();
	});

	it('runs only once when clicked twice while the folder check is pending (BUG-011)', async () => {
		const jar = 'C:/jars/server.jar';
		const folderCheck = deferred<PathValidationResult>();
		mockInvoke('validate_path', (args) =>
			args?.path === jar ? { exists: true, isDirectory: false, isFile: true } : folderCheck.promise,
		);
		mockInvoke('initialize_server', () => ({
			ok: true,
			message: '',
			id: 'server-1',
			file: jar,
			directory: 'C:/servers/Test',
		}));

		const { result } = renderHook(() => useCreateServer(), { wrapper });
		await waitFor(() => expect(result.current.isResolvingServersRootPath).toBe(false));
		act(() => {
			result.current.setServerName('Test');
			result.current.updateField('file', jar);
			result.current.updateField(
				'provider',
				createProvider('vanilla', { file: jar, minecraft_version: '1.21.4', provider_version: '1.21.4' }),
			);
			result.current.updateField('auto_agree_eula', true);
		});

		let first!: Promise<void>;
		let second!: Promise<void>;
		act(() => {
			first = result.current.createServer();
			second = result.current.createServer();
		});
		// The Create button is already disabled while the folder check runs.
		expect(result.current.isSubmitting).toBe(true);
		await act(async () => {
			folderCheck.resolve({ exists: false, isDirectory: false, isFile: false });
			await Promise.all([first, second]);
		});

		const initCalls = invokeMock.mock.calls.filter(([cmd]) => cmd === 'initialize_server');
		expect(initCalls).toHaveLength(1);
		expect(addServer).toHaveBeenCalledTimes(1);
		expect(result.current.createdServerId).toBe('server-1');
		expect(result.current.isSubmitting).toBe(false);
	});

	const java21: JavaRuntimeInfo = {
		executablePath: 'C:/jdk21/bin/java.exe',
		majorVersion: 21,
		version: '21.0.1',
		source: 'managed',
	};
	const forge = createProvider('forge', { minecraft_version: '1.21.4', provider_version: '54.1.0' });
	const modpack = {
		projectId: 'pack',
		slug: 'pack',
		title: 'Pack',
		pageUrl: '',
		version: { versionId: 'v1', fileUrl: 'https://cdn.modrinth.com/pack.mrpack', versionType: 'release' } as ModrinthVersion,
	};
	const installed = {
		file: 'C:/servers/Test/run.bat',
		providerName: 'forge',
		loaderVersion: '54.1.0',
		minecraftVersion: '1.21.4',
		jdkVersions: [],
	};

	it.each([
		{
			path: 'a Forge server',
			command: 'install_loader_server',
			pick: (wizard: ReturnType<typeof useCreateServer>) => wizard.updateField('provider', forge),
		},
		{
			path: 'a modpack',
			command: 'install_modrinth_modpack',
			pick: (wizard: ReturnType<typeof useCreateServer>) => wizard.setModpack(modpack),
		},
	])('waits for the Java scan before installing $path (BUG-049)', async ({ command, pick }) => {
		const scan = deferred<JavaRuntimeInfo[]>();
		waitForRuntimes.mockImplementationOnce(() => scan.promise);
		mockInvoke('validate_path', () => ({ exists: false, isDirectory: false, isFile: false }));
		mockInvoke(command, () => installed);
		mockInvoke('initialize_server', () => ({
			ok: true,
			message: '',
			id: 'server-1',
			file: installed.file,
			directory: 'C:/servers/Test',
		}));
		const installs = () => invokeMock.mock.calls.filter(([cmd]) => cmd === command);

		const { result } = renderHook(() => useCreateServer(), { wrapper });
		await waitFor(() => expect(result.current.isResolvingServersRootPath).toBe(false));
		act(() => {
			result.current.setServerName('Test');
			pick(result.current);
			result.current.updateField('auto_agree_eula', true);
		});

		let first!: Promise<void>;
		let second!: Promise<void>;
		await act(async () => {
			first = result.current.createServer();
		});
		// A second click during the wait is still ignored (BUG-011).
		await act(async () => {
			second = result.current.createServer();
		});
		expect(installs()).toHaveLength(0);
		expect(result.current.isSubmitting).toBe(true);
		expect(toast.promise).toHaveBeenCalledTimes(1);

		await act(async () => {
			scan.resolve([java21]);
			await Promise.all([first, second]);
		});
		expect(installs()).toHaveLength(1);
		expect(installs()[0][1]).toMatchObject({ payload: { javaExecutable: java21.executablePath } });
		expect(result.current.error).toBeNull();
		expect(result.current.createdServerId).toBe('server-1');
	});
});
