import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Toaster } from 'sonner';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import { SleepModeSettingsSection } from './sleep-mode-section';

vi.mock(import('@/data/user'), async (importOriginal) => ({
	...(await importOriginal()),
	useExperience: () => ({ level: 'standard', isBeginner: false, isAdvanced: false, atLeast: () => true }),
	useReducedMotionSetting: () => true,
}));
vi.mock('@tauri-apps/api/webview', () => ({
	getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

const updateServer = vi.fn();
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ updateServer }),
}));

const context = {
	server: {} as Server,
	isFormLocked: false,
	isBusy: false,
	updateSettingsField: vi.fn(),
};
vi.mock('./context', () => ({ useEditServerSettings: () => context }));

const makeServer = (over: Partial<Server> = {}): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), {
		id: 'srv',
		file: 'server.jar',
		directory: 'C:/servers/Survival',
	}),
	sleep_enabled: false,
	sleep_idle_minutes: 15,
	sleep_motd: '§eSleeping. §7Join to wake this server',
	...over,
});

const renderSection = () =>
	render(
		<>
			<SleepModeSettingsSection />
			<Toaster />
		</>,
	);

beforeEach(() => {
	updateServer.mockClear();
	context.updateSettingsField.mockClear();
	context.server = makeServer();
	context.isFormLocked = false;
	context.isBusy = false;
	mockInvoke('get_server_icon', () => null);
	mockInvoke('set_server_sleep_settings', () => undefined);
});

describe('SleepModeSettingsSection', () => {
	it('keeps the idle time and sleeping MOTD editable when auto sleep is off', () => {
		renderSection();

		expect(screen.getByRole('checkbox', { name: 'Sleep when no one is playing' })).not.toBeChecked();
		expect(screen.getByRole('radio', { name: '5 minutes' })).toBeEnabled();
		expect(screen.getByRole('textbox', { name: 'Sleeping server list message (MOTD) line 1' })).toHaveAttribute(
			'contenteditable',
			'true',
		);
	});

	it('explains that the idle time and MOTD are used whenever the server sleeps', () => {
		renderSection();
		expect(
			screen.getByText(/Used whenever the server sleeps, automatically or when you press Sleep\./),
		).toBeInTheDocument();
	});

	it('shows the server name and the icon tile in the MOTD editor', async () => {
		mockInvoke('get_server_icon', () => 'data:image/png;base64,AAAA');
		renderSection();

		expect(screen.getByText('Survival')).toBeInTheDocument();
		await waitFor(() =>
			expect(screen.getByRole('button', { name: 'Change server icon' }).querySelector('img')).toHaveAttribute(
				'src',
				'data:image/png;base64,AAAA',
			),
		);
	});

	it('stays editable while the server runs, since it saves on its own', () => {
		// The shared form is locked for a running server; this section is not.
		context.isFormLocked = true;
		context.server = makeServer({ status: 'online' });
		renderSection();

		expect(screen.getByRole('checkbox', { name: 'Sleep when no one is playing' })).toBeEnabled();
		expect(screen.getByRole('radio', { name: '5 minutes' })).toBeEnabled();
		expect(screen.getByRole('button', { name: 'Add a server icon' })).toBeEnabled();
	});

	it('is read-only only while the page is busy', () => {
		context.isBusy = true;
		renderSection();
		expect(screen.getByRole('radio', { name: '5 minutes' })).toBeDisabled();
		expect(screen.getByRole('button', { name: 'Add a server icon' })).toBeDisabled();
	});

	it('saves the sleep settings directly, also with auto sleep off', async () => {
		context.server = makeServer({ status: 'online' });
		renderSection();

		fireEvent.click(screen.getByRole('radio', { name: '30 minutes' }));
		fireEvent.click(await screen.findByRole('button', { name: /Save sleep settings/ }));

		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith('set_server_sleep_settings', {
				directory: 'C:/servers/Survival',
				sleepEnabled: false,
				sleepIdleMinutes: 30,
				sleepMotd: '§eSleeping. §7Join to wake this server',
			}),
		);
		await waitFor(() =>
			expect(updateServer).toHaveBeenCalledWith('srv', {
				sleep_enabled: false,
				sleep_idle_minutes: 30,
				sleep_motd: '§eSleeping. §7Join to wake this server',
			}),
		);
		// The page's form follows, so its own save does not write the old values back.
		expect(context.updateSettingsField).toHaveBeenCalledWith('sleep_idle_minutes', 30);
		expect(invokeMock).not.toHaveBeenCalledWith('update_server_settings', expect.anything());
	});
});
