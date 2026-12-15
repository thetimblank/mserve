import React from 'react';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { renderHook, waitFor } from '@testing-library/react';
import { mockInvoke } from '@/test/tauri-mock';
import { registerMserveRepairHandler } from '@/lib/mserve-repair-controller';
import { createProvider } from '@/lib/server-provider';
import { ServersProvider, useServers, type Server } from './servers';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const STORAGE_KEY = 'mserve.servers.v4';

const storedServer = (id: string, ram: number): Partial<Server> => ({
	id,
	name: id,
	directory: `C:/servers/${id}`,
	file: 'server.jar',
	ram,
	storage_limit: 200,
	auto_backup: [],
	auto_backup_interval: 120,
	auto_restart: false,
	custom_flags: [],
	provider: createProvider('paper', { file: 'server.jar' }),
	telemetry_host: '127.0.0.1',
	telemetry_port: 25565,
	created_at: '2026-01-01T00:00:00.000Z',
});

const diskConfig = (id: string, ram: number) => ({
	...storedServer(id, ram),
	backup_policy: 'smart',
	backup_max_count: 0,
	backup_max_age_days: 0,
	backup_scope: ['worlds'],
	sleep_enabled: false,
	sleep_idle_minutes: 15,
	sleep_motd: '§eSleeping. §7Join to wake this server',
	java_installation: null,
});

afterEach(() => {
	window.localStorage.clear();
});

describe('ServersProvider disk sync', () => {
	it('applies mserve.json changes for every server, not just the first one that changed', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a', 2), storedServer('b', 2)]));
		// Real IPC resolves on a later task, so React re-renders between servers.
		mockInvoke('sync_server_mserve_json', async (args) => {
			await new Promise((resolve) => setTimeout(resolve, 5));
			const id = String(args?.directory).split('/').pop() ?? '';
			return { status: 'synced', message: '', updated: false, config: diskConfig(id, 8) };
		});

		const wrapper = ({ children }: { children: React.ReactNode }) => <ServersProvider>{children}</ServersProvider>;
		const { result } = renderHook(() => useServers(), { wrapper });

		await waitFor(() => {
			expect(result.current.servers.map((server) => server.ram)).toEqual([8, 8]);
		});
	});

	it('keeps the stored ids when mserve.json files hold other ones, while applying their settings', async () => {
		// A copied folder: both files hold the same id, and neither matches the store.
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a', 2), storedServer('b', 2)]));
		const sentIds: unknown[] = [];
		mockInvoke('sync_server_mserve_json', (args) => {
			sentIds.push(args?.id);
			return { status: 'synced', message: '', updated: false, config: diskConfig('file-id', 8) };
		});

		const wrapper = ({ children }: { children: React.ReactNode }) => <ServersProvider>{children}</ServersProvider>;
		const { result } = renderHook(() => useServers(), { wrapper });

		await waitFor(() => {
			expect(result.current.servers.map((server) => server.ram)).toEqual([8, 8]);
		});
		expect(result.current.servers.map((server) => server.id)).toEqual(['a', 'b']);
		// The backend puts these into the files, which telemetry is recorded under.
		expect(sentIds).toEqual(['a', 'b']);
	});

	it('changes nothing when only the id in mserve.json differs', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a', 2), storedServer('b', 2)]));
		// Only `b` gets new settings, which marks when the sync of `a` is over.
		mockInvoke('sync_server_mserve_json', (args) => ({
			status: 'synced',
			message: '',
			updated: false,
			config: diskConfig('file-id', String(args?.directory).endsWith('/b') ? 8 : 2),
		}));

		const seen = new Set<Server>();
		const wrapper = ({ children }: { children: React.ReactNode }) => <ServersProvider>{children}</ServersProvider>;
		const { result } = renderHook(
			() => {
				const { servers } = useServers();
				if (servers[0]) seen.add(servers[0]);
				return servers;
			},
			{ wrapper },
		);

		await waitFor(() => {
			expect(result.current[1]?.ram).toBe(8);
		});
		expect(seen.size).toBe(1);
		expect(result.current[0].id).toBe('a');
	});

	it('keeps the server id when mserve.json is rebuilt through the repair dialog', async () => {
		window.localStorage.setItem(STORAGE_KEY, JSON.stringify([storedServer('a', 2)]));
		mockInvoke('sync_server_mserve_json', () => ({
			status: 'needs_setup',
			message: '',
			updated: false,
			config: diskConfig('fallback-id', 2),
		}));
		// Like the backend: the supplied id wins, otherwise a corrupt file gets a fresh one.
		const repairIds: (string | undefined)[] = [];
		mockInvoke('repair_server_mserve_json', (args) => {
			const payload = args?.payload as { id?: string; ram: number };
			repairIds.push(payload.id);
			return {
				status: 'synced',
				message: '',
				updated: true,
				config: diskConfig(payload.id ?? 'srv-fresh', payload.ram),
			};
		});
		// The user confirms the dialog with 6 GB.
		const unregister = registerMserveRepairHandler(({ options, resolve }) =>
			resolve({ ...options, ram: 6 }),
		);

		try {
			const wrapper = ({ children }: { children: React.ReactNode }) => (
				<ServersProvider>{children}</ServersProvider>
			);
			const { result } = renderHook(() => useServers(), { wrapper });

			await waitFor(() => {
				expect(result.current.servers.map((server) => server.ram)).toEqual([6]);
			});
			expect(repairIds).toEqual(['a']);
			expect(result.current.servers.map((server) => server.id)).toEqual(['a']);
		} finally {
			unregister();
		}
	});
});
