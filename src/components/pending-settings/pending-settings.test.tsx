import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Toaster } from 'sonner';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import type { PendingSettings } from '@/lib/pending-settings';
import { emitTauriEvent, invokeMock, mockInvoke } from '@/test/tauri-mock';
import { EditServerSettingsProvider, useEditServerSettings } from '@/components/edit-server-settings/context';

import { PendingBadge } from './pending-badge';
import { PendingSettingsBanner } from './pending-settings-banner';
import { PendingSettingsProvider, usePendingSettings } from './pending-settings-context';

const updateServer = vi.fn();
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ updateServer }),
}));
vi.mock('@/data/user', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/user')>()),
	useUser: () => ({ user: { java_installation_default: '' } }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

const DIRECTORY = 'C:/servers/Survival';

const makeServer = (over: Partial<Server> = {}): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), { id: 'srv', file: 'server.jar', directory: DIRECTORY }),
	ram: 4,
	ram_mode: 'manual',
	status: 'online',
	...over,
});

let pending: PendingSettings;

beforeEach(() => {
	updateServer.mockClear();
	pending = { count: 0 };
	mockInvoke('get_pending_settings', () => pending);
	mockInvoke('discard_pending_settings', () => {
		pending = { count: 0 };
	});
});

describe('PendingSettingsBanner', () => {
	it('says how many changes wait for the next start, and offers a restart', async () => {
		pending = { count: 3, mserve: { ram: 6 }, properties: { motd: 'Hi', pvp: 'false' } };
		const onRestart = vi.fn();
		render(
			<PendingSettingsProvider server={makeServer()}>
				<PendingSettingsBanner onRestart={onRestart} />
			</PendingSettingsProvider>,
		);

		expect(await screen.findByText('3 changes apply on the next start.')).toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: /Restart now/ }));
		expect(onRestart).toHaveBeenCalledOnce();
	});

	it('discards the pending changes', async () => {
		pending = { count: 1, mserve: { ram: 6 } };
		render(
			<PendingSettingsProvider server={makeServer({ status: 'offline' })}>
				<PendingSettingsBanner />
				<Toaster />
			</PendingSettingsProvider>,
		);

		await screen.findByText('1 change applies on the next start.');
		// Nothing to restart while the server is down.
		expect(screen.queryByRole('button', { name: /Restart now/ })).not.toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: /Discard/ }));

		await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument());
		expect(invokeMock).toHaveBeenCalledWith('discard_pending_settings', { directory: DIRECTORY });
	});

	it('goes away once a start applied the changes', async () => {
		pending = { count: 2, mserve: { ram: 6, auto_restart: true } };
		render(
			<PendingSettingsProvider server={makeServer()}>
				<PendingSettingsBanner />
			</PendingSettingsProvider>,
		);
		await screen.findByText('2 changes apply on the next start.');

		pending = { count: 0 };
		// Another server's start is none of its business.
		act(() => emitTauriEvent('server-runtime-state', { directory: 'C:/servers/Other', state: 'starting' }));
		expect(screen.getByRole('status')).toBeInTheDocument();
		act(() => emitTauriEvent('server-runtime-state', { directory: DIRECTORY, state: 'starting' }));

		await waitFor(() => expect(screen.queryByRole('status')).not.toBeInTheDocument());
	});
});

/** A field of the settings form, the way the sections render one. */
const RamField: React.FC = () => {
	const { settingsForm, updateSettingsField } = useEditServerSettings();
	const { isMservePending } = usePendingSettings();
	return (
		<label>
			RAM
			<input
				type='number'
				value={settingsForm.ram}
				onChange={(event) => updateSettingsField('ram', Number(event.target.value))}
			/>
			<PendingBadge show={isMservePending('ram')} />
		</label>
	);
};

const renderForm = (server: Server) =>
	render(
		<PendingSettingsProvider server={server}>
			<EditServerSettingsProvider server={server} javaRuntimes={[]}>
				<RamField />
			</EditServerSettingsProvider>
			<Toaster />
		</PendingSettingsProvider>,
	);

describe('the settings form while the server runs', () => {
	it('shows the pending value with a Pending badge', async () => {
		pending = { count: 1, mserve: { ram: 6 } };
		renderForm(makeServer());

		await waitFor(() => expect(screen.getByRole('spinbutton', { name: /RAM/ })).toHaveValue(6));
		expect(screen.getByText('Pending')).toBeInTheDocument();
		// The overlay is the baseline, so nothing reads as an edit to save.
		await act(async () => {});
		expect(invokeMock).not.toHaveBeenCalledWith('update_server_settings', expect.anything());
	});

	it('auto-saves an edit as staged and shows it as pending', async () => {
		mockInvoke('update_server_settings', () => {
			pending = { count: 1, mserve: { ram: 8 } };
			return {
				directory: DIRECTORY,
				file: 'server.jar',
				provider: makeServer().provider,
				telemetryHost: '127.0.0.1',
				telemetryPort: 25565,
				staged: true,
			};
		});
		renderForm(makeServer());

		fireEvent.change(screen.getByRole('spinbutton', { name: /RAM/ }), { target: { value: '8' } });

		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith(
				'update_server_settings',
				expect.objectContaining({ payload: expect.objectContaining({ ram: 8 }) }),
			),
		);
		await waitFor(() => expect(screen.getByText('Pending')).toBeInTheDocument());
		expect(screen.getByRole('spinbutton', { name: /RAM/ })).toHaveValue(8);
		// The saved settings didn't change, so the app's copy keeps them.
		expect(updateServer).not.toHaveBeenCalled();
	});
});
