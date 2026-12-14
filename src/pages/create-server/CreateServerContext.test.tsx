import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, renderHook, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { createProvider } from '@/lib/server-provider';
import { CreateServerProvider, useCreateServer, type PathValidationResult } from './CreateServerContext';

vi.mock('sonner', () => ({
	toast: {
		error: vi.fn(),
		success: vi.fn(),
		promise: (promise: Promise<unknown>) => ({ unwrap: () => promise }),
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
vi.mock('@/data/java-runtimes', () => ({ useJavaRuntimes: () => ({ runtimes: [], isLoading: false }) }));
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
});
