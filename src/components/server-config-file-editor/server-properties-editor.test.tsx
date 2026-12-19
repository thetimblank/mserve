import { fireEvent, render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Toaster } from 'sonner';
import { describe, expect, it, vi } from 'vitest';

import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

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

const renderEditor = async ({ rconManaged = true, content = CONTENT } = {}) => {
	mockInvoke('get_server_rcon', () => rconManaged);
	mockInvoke('read_managed_server_config_file', () => ({
		fileName: 'server.properties',
		content,
		warning: null,
	}));
	render(
		<MemoryRouter>
			<ServerPropertiesFileEditor serverDirectory='C:/servers/Survival' definition={definition()} />
			<Toaster />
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
			expect(link).toHaveAttribute('href', '/#telemetry-rcon');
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

describe('ServerPropertiesFileEditor booleans missing from the file (BUG-034)', () => {
	const checkbox = (key: string) => {
		const found = document.getElementById(`managed-config-${key}`);
		if (!found) throw new Error(`${key} checkbox missing`);
		return found;
	};

	/** Clicks Save in the unsaved-changes toast and returns what was written. */
	const save = async () => {
		let written = '';
		mockInvoke('write_managed_server_config_file', (args) => {
			written = (args as { payload: { content: string } }).payload.content;
			return { fileName: 'server.properties', content: written, warning: null };
		});
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));
		await vi.waitFor(() => expect(written).not.toBe(''));
		return written;
	};

	it('shows a missing boolean as the server default', async () => {
		await renderEditor();

		expect(checkbox('online-mode')).toBeChecked();
		expect(checkbox('white-list')).not.toBeChecked();
	});

	it.each(['online-mode=false', 'online-mode='])('shows %s as off, as the server reads it', async (line) => {
		await renderEditor({ content: `${CONTENT}\n${line}` });

		expect(checkbox('online-mode')).not.toBeChecked();
	});

	it('leaves a missing boolean out when it is toggled back to the default', async () => {
		await renderEditor();

		fireEvent.click(checkbox('online-mode'));
		expect(checkbox('online-mode')).not.toBeChecked();
		expect(await screen.findByText('You have unsaved changes')).toBeInTheDocument();
		fireEvent.click(checkbox('online-mode'));
		expect(checkbox('online-mode')).toBeChecked();
		await vi.waitFor(() => expect(screen.queryByText('You have unsaved changes')).not.toBeInTheDocument());

		fireEvent.change(screen.getByLabelText('Level Name'), { target: { value: 'other' } });
		const written = await save();
		expect(written).toContain('level-name=other');
		expect(written).not.toMatch(/^(online-mode|white-list)=/m);
	});

	it('saves a missing boolean the user turned off', async () => {
		await renderEditor();

		fireEvent.click(checkbox('online-mode'));
		expect(await save()).toMatch(/^online-mode=false$/m);
	});
});

describe('ServerPropertiesFileEditor MOTD field', () => {
	it('is a plain text input holding the stored, escaped string, saved back as typed', async () => {
		await renderEditor({ content: CONTENT.replace('motd=A Minecraft Server', 'motd=\\u00A7aHi\\nThere') });

		const field = screen.getByLabelText('MOTD');
		expect(field.tagName).toBe('INPUT');
		expect(field).toHaveValue('\\u00A7aHi\\nThere');
		// No rich editor here: that lives in the Server List settings.
		expect(screen.queryByRole('textbox', { name: /MOTD line 1/ })).not.toBeInTheDocument();

		let written = '';
		mockInvoke('write_managed_server_config_file', (args) => {
			written = (args as { payload: { content: string } }).payload.content;
			return { fileName: 'server.properties', content: written, warning: null };
		});
		fireEvent.change(field, { target: { value: '\\u00A7cBye' } });
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));
		await vi.waitFor(() => expect(written).toMatch(/^motd=\\u00A7cBye$/m));
	});
});

describe('ServerPropertiesFileEditor cleared fields (BUG-033)', () => {
	it('names the cleared field and writes nothing', async () => {
		await renderEditor({ content: `${CONTENT}\nserver-port=25570` });

		fireEvent.change(screen.getByLabelText('Server port'), { target: { value: '' } });
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));

		expect(await screen.findByText('Server port must be a whole number.')).toBeInTheDocument();
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());
	});
});
