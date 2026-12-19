import { describe, expect, it } from 'vitest';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { mockInvoke } from '@/test/tauri-mock';

import {
	describePendingCount,
	isJvmRunningStatus,
	overlayPendingOnServer,
	resolveLaunchJavaFields,
	resolvePendingSectionIds,
} from './pending-settings';

const server = (): Server =>
	buildCreatedServer(createDefaultServerSetupForm(), {
		id: 'srv',
		file: 'server.jar',
		directory: 'C:/servers/Survival',
	});

describe('overlayPendingOnServer', () => {
	it('shows the pending values in place of the saved ones', () => {
		const saved = { ...server(), ram: 4, auto_restart: false, java_installation: 'C:/java/bin/java.exe' };
		const shown = overlayPendingOnServer(saved, {
			count: 3,
			mserve: { ram: 6, auto_restart: true, java_installation: null },
		});
		expect(shown.ram).toBe(6);
		expect(shown.auto_restart).toBe(true);
		// `null` is "automatic".
		expect(shown.java_installation).toBeUndefined();
		expect(saved.ram).toBe(4);
	});

	it('keeps the server jar name when the pending provider has its own', () => {
		const saved = server();
		const shown = overlayPendingOnServer(saved, {
			count: 1,
			mserve: { provider: { ...saved.provider, minecraft_version: '1.21.4', file: 'other.jar' } },
		});
		expect(shown.provider.minecraft_version).toBe('1.21.4');
		expect(shown.provider.file).toBe(saved.file);
	});
});

describe('resolveLaunchJavaFields', () => {
	it('picks Java for the provider and override the next start applies', async () => {
		const saved = { ...server(), java_installation: 'C:/java17/bin/java.exe' };
		mockInvoke('get_pending_settings', () => ({
			count: 2,
			mserve: {
				java_installation: null,
				provider: { ...saved.provider, minecraft_version: '1.21.4' },
			},
		}));
		const launch = await resolveLaunchJavaFields(saved);
		expect(launch.java_installation).toBeUndefined();
		expect(launch.provider.minecraft_version).toBe('1.21.4');
	});

	it('keeps the saved values when the set cannot be read', async () => {
		const saved = { ...server(), java_installation: 'C:/java17/bin/java.exe' };
		mockInvoke('get_pending_settings', () => {
			throw new Error('unreadable');
		});
		expect(await resolveLaunchJavaFields(saved)).toEqual(saved);
	});
});

describe('resolvePendingSectionIds', () => {
	it('marks the sections that hold each pending change', () => {
		const saved = server();
		const ids = resolvePendingSectionIds(
			{
				count: 5,
				mserve: {
					ram: 6,
					rcon_enabled: false,
					provider: { ...saved.provider, supported_telemetry: [] },
				},
				properties: { motd: 'Hi', 'max-players': '40' },
			},
			saved,
		);
		expect([...ids].sort()).toEqual(['general', 'server-list', 'server-properties', 'telemetry-rcon']);
	});

	it('puts a jar update, with its new version, under General', () => {
		const saved = server();
		const ids = resolvePendingSectionIds(
			{
				count: 2,
				jar: { sourceName: 'paper.jar' },
				mserve: { provider: { ...saved.provider, minecraft_version: '1.99' } },
			},
			saved,
		);
		expect([...ids]).toEqual(['general']);
	});
});

describe('pending copy', () => {
	it('counts in the singular for one change', () => {
		expect(describePendingCount(1)).toBe('1 change applies on the next start');
		expect(describePendingCount(3)).toBe('3 changes apply on the next start');
	});

	it('stages only while a JVM runs', () => {
		expect(isJvmRunningStatus('online')).toBe(true);
		expect(isJvmRunningStatus('starting')).toBe(true);
		expect(isJvmRunningStatus('closing')).toBe(true);
		expect(isJvmRunningStatus('sleeping')).toBe(false);
		expect(isJvmRunningStatus('offline')).toBe(false);
		expect(isJvmRunningStatus('crashed')).toBe(false);
	});
});
