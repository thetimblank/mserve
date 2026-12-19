import React from 'react';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Toaster } from 'sonner';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { PendingSettingsProvider } from '@/components/pending-settings/pending-settings-context';
import type { UpdateServerSettingsPayload } from '@/pages/server/server-types';

import { EditServerSettingsProvider, useEditServerSettings } from './context';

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
	status: 'offline',
	...over,
});

/** The RAM field and a Move button, the way the sections use the form. */
const Fields: React.FC = () => {
	const { settingsForm, updateSettingsField, moveServerDirectory, saveStatus } = useEditServerSettings();
	return (
		<>
			<label>
				RAM
				<input
					type='number'
					value={settingsForm.ram}
					onChange={(event) => updateSettingsField('ram', Number(event.target.value))}
				/>
			</label>
			<button type='button' onClick={() => moveServerDirectory('D:/servers/Survival')}>
				Move
			</button>
			<span data-testid='status'>{saveStatus}</span>
		</>
	);
};

const renderForm = (server = makeServer()) =>
	render(
		<PendingSettingsProvider server={server}>
			<EditServerSettingsProvider server={server} javaRuntimes={[]}>
				<Fields />
			</EditServerSettingsProvider>
			<Toaster />
		</PendingSettingsProvider>,
	);

const settingsSaves = () =>
	invokeMock.mock.calls
		.filter(([command]) => command === 'update_server_settings')
		.map(([, args]) => (args as { payload: UpdateServerSettingsPayload }).payload);

const savedResult = (payload: UpdateServerSettingsPayload) => ({
	directory: payload.new_directory ?? DIRECTORY,
	file: 'server.jar',
	provider: makeServer().provider,
	telemetryHost: '127.0.0.1',
	telemetryPort: 25565,
	staged: false,
});

beforeEach(() => {
	updateServer.mockClear();
	mockInvoke('get_pending_settings', () => ({ count: 0 }));
});

describe('the settings form auto-saves', () => {
	it('does not save when it opens', async () => {
		renderForm();
		await act(async () => {});
		expect(settingsSaves()).toEqual([]);
	});

	it('keeps a value typed while a save runs, and saves it next', async () => {
		let finishFirst: (value: unknown) => void = () => {};
		mockInvoke('update_server_settings', (args) => {
			const { payload } = args as { payload: UpdateServerSettingsPayload };
			if (payload.ram === 8) return new Promise((resolve) => (finishFirst = () => resolve(savedResult(payload))));
			return savedResult(payload);
		});
		renderForm();
		const ram = screen.getByRole('spinbutton', { name: /RAM/ });

		fireEvent.change(ram, { target: { value: '8' } });
		await waitFor(() => expect(settingsSaves()).toHaveLength(1));
		fireEvent.change(ram, { target: { value: '9' } });
		await act(async () => finishFirst(undefined));

		expect(ram).toHaveValue(9);
		await waitFor(() => expect(settingsSaves().map((payload) => payload.ram)).toEqual([8, 9]));
	});

	it('moves the folder only through its explicit action', async () => {
		mockInvoke('update_server_settings', (args) =>
			savedResult((args as { payload: UpdateServerSettingsPayload }).payload),
		);
		renderForm();

		fireEvent.change(screen.getByRole('spinbutton', { name: /RAM/ }), { target: { value: '6' } });
		await waitFor(() => expect(settingsSaves()).toHaveLength(1));
		expect(settingsSaves()[0].new_directory).toBeUndefined();

		fireEvent.click(screen.getByRole('button', { name: 'Move' }));
		await waitFor(() => expect(settingsSaves()).toHaveLength(2));
		expect(settingsSaves()[1].new_directory).toBe('D:/servers/Survival');
		expect(await screen.findByText('Server folder moved.')).toBeInTheDocument();
	});

	it('does not retry a failed move with every later edit', async () => {
		mockInvoke('update_server_settings', (args) => {
			const { payload } = args as { payload: UpdateServerSettingsPayload };
			if (payload.new_directory) return Promise.reject('A folder with that name already exists.');
			return savedResult(payload);
		});
		renderForm();

		fireEvent.click(screen.getByRole('button', { name: 'Move' }));
		expect(await screen.findByText('A folder with that name already exists.')).toBeInTheDocument();

		fireEvent.change(screen.getByRole('spinbutton', { name: /RAM/ }), { target: { value: '6' } });
		await waitFor(() => expect(settingsSaves()).toHaveLength(2));
		expect(settingsSaves()[1]).toEqual(expect.objectContaining({ ram: 6, new_directory: undefined }));
	});
});
