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

	/** Records the auto-saves; `last()` waits for one and returns what it wrote. */
	const captureWrites = () => {
		const writes: string[] = [];
		mockInvoke('write_managed_server_config_file', (args) => {
			const content = (args as { payload: { content: string } }).payload.content;
			writes.push(content);
			return { fileName: 'server.properties', content, warning: null };
		});
		return {
			last: async () => {
				await vi.waitFor(() => expect(writes.length).toBeGreaterThan(0));
				return writes[writes.length - 1];
			},
		};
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

	it('leaves a missing boolean out when another field saves', async () => {
		await renderEditor();
		const writes = captureWrites();

		fireEvent.change(screen.getByLabelText('Level Name'), { target: { value: 'other' } });
		const written = await writes.last();
		expect(written).toContain('level-name=other');
		expect(written).not.toMatch(/^(online-mode|white-list)=/m);
	});

	it('saves a missing boolean the user turned off, as soon as it is clicked', async () => {
		await renderEditor();
		const writes = captureWrites();

		fireEvent.click(checkbox('online-mode'));
		expect(await writes.last()).toMatch(/^online-mode=false$/m);
		expect(await screen.findByText('Saved')).toBeInTheDocument();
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
		await vi.waitFor(() => expect(written).toMatch(/^motd=\\u00A7cBye$/m));
	});
});

describe('ServerPropertiesFileEditor cleared fields (BUG-033)', () => {
	it('names the cleared field and writes nothing', async () => {
		await renderEditor({ content: `${CONTENT}\nserver-port=25570` });

		fireEvent.change(screen.getByLabelText('Server port'), { target: { value: '' } });

		expect(await screen.findByText('Server port must be a whole number.')).toBeInTheDocument();
		expect(screen.getByText('Not saved')).toBeInTheDocument();
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());
	});
});

describe('ServerPropertiesFileEditor refused saves (BUG-079)', () => {
	it('keeps the reason in view wherever the form is scrolled', async () => {
		await renderEditor({ content: `${CONTENT}\nserver-port=25570` });

		fireEvent.change(screen.getByLabelText('Server port'), { target: { value: '' } });

		// jsdom has no layout, so this checks what makes the message stick.
		expect(await screen.findByText('Server port must be a whole number.')).toHaveClass('sticky', 'bottom-4');
	});
});
