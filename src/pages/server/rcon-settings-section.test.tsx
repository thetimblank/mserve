import { fireEvent, render, screen } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import type { Server } from '@/data/servers';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import { RCON_OFF_SIDE_EFFECTS, RconSettingsSection } from './rcon-settings-section';

const server = { directory: 'C:/servers/Survival' } as Server;

const renderSection = async (enabled: boolean, disabled = false) => {
	mockInvoke('get_server_rcon', () => enabled);
	mockInvoke('set_server_rcon', () => undefined);
	render(<RconSettingsSection server={server} disabled={disabled} />);
	const toggle = screen.getByRole('checkbox', { name: 'Let mserve use RCON' });
	if (!disabled) await vi.waitFor(() => expect(toggle).toBeEnabled());
	return toggle;
};

describe('RconSettingsSection', () => {
	it('shows no warning while mserve uses RCON', async () => {
		const toggle = await renderSection(true);
		expect(toggle).toBeChecked();
		expect(screen.queryByRole('note')).not.toBeInTheDocument();
	});

	it('turning RCON off saves it and warns, under the option, what stops working', async () => {
		const toggle = await renderSection(true);
		fireEvent.click(toggle);

		await vi.waitFor(() => expect(toggle).not.toBeChecked());
		expect(invokeMock).toHaveBeenCalledWith('set_server_rcon', { directory: server.directory, enabled: false });
		const warning = screen.getByRole('note');
		for (const effect of RCON_OFF_SIDE_EFFECTS) {
			expect(warning).toHaveTextContent(effect);
		}
		// No dialog interrupts the change.
		expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
		expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
	});

	it('shows the warning for a server that already has RCON off', async () => {
		const toggle = await renderSection(false);
		expect(toggle).not.toBeChecked();
		expect(screen.getByRole('note')).toHaveTextContent('RCON is off.');
	});

	it('keeps the toggle locked while the server runs', async () => {
		const toggle = await renderSection(true, true);
		expect(toggle).toBeDisabled();
	});
});
