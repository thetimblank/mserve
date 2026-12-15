import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { describe, expect, it, vi } from 'vitest';

import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { mockInvoke } from '@/test/tauri-mock';

import ServerPropertiesFileEditor from './server-properties-editor';

vi.mock(import('@/data/user'), async (importOriginal) => ({
	...(await importOriginal()),
	useExperience: () => ({ level: 'advanced', isBeginner: false, isAdvanced: true, atLeast: () => true }),
}));

const definition = () => {
	const found = getManagedServerConfigFileDefinitions('plugin', 'paper').find(
		(entry) => entry.kind === 'server-properties',
	);
	if (!found) throw new Error('server.properties definition missing');
	return found;
};

const CONTENT = [
	'motd=A Minecraft Server',
	'enable-rcon=true',
	'broadcast-rcon-to-ops=false',
	'rcon.port=25575',
	'level-name=world',
].join('\n');

const renderEditor = async ({ rconManaged = true } = {}) => {
	mockInvoke('get_server_rcon', () => rconManaged);
	mockInvoke('read_managed_server_config_file', () => ({
		fileName: 'server.properties',
		content: CONTENT,
		warning: null,
	}));
	render(
		<MemoryRouter>
			<ServerPropertiesFileEditor serverDirectory='C:/servers/Survival' definition={definition()} />
		</MemoryRouter>,
	);
	// The file loads asynchronously; wait until the editor unlocks.
	await vi.waitFor(() => expect(screen.getByLabelText('Level Name')).toBeEnabled());
};

describe('ServerPropertiesFileEditor advanced section (BUG-028)', () => {
	it('shows the RCON keys mserve forces on start as read-only, with an explanation', async () => {
		await renderEditor();

		for (const label of ['Enable Rcon', 'Broadcast Rcon To Ops']) {
			const field = screen.getByLabelText(label);
			expect(field).toBeDisabled();
			expect(field).toHaveAttribute('readonly');
		}
		expect(screen.getByLabelText('Enable Rcon')).toHaveValue('true');
		expect(screen.getAllByText(/mserve manages RCON/i).length).toBeGreaterThan(0);
		// The note says where to turn it off, and links there.
		for (const link of screen.getAllByRole('link', { name: 'Let mserve use RCON' })) {
			expect(link).toHaveAttribute('href', '/#rcon');
		}

		// Keys mserve doesn't force stay editable.
		expect(screen.getByLabelText('Level Name')).toBeEnabled();
		expect(screen.getByLabelText('Rcon Port')).toBeEnabled();
	});

	it('lets the RCON keys be edited once RCON is turned off for the server', async () => {
		await renderEditor({ rconManaged: false });

		await vi.waitFor(() => expect(screen.getByLabelText('Enable Rcon')).toBeEnabled());
		expect(screen.getByLabelText('Broadcast Rcon To Ops')).toBeEnabled();
		expect(screen.queryByText(/mserve manages RCON/i)).not.toBeInTheDocument();
	});
});
