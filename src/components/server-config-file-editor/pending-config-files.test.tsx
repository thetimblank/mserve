import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Toaster } from 'sonner';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { PendingSettingsProvider } from '@/components/pending-settings/pending-settings-context';
import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import type { PendingSettings } from '@/lib/pending-settings';
import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import JsonArrayConfigFileEditor from './json-array-editor';
import PlainTextConfigFileEditor from './plain-text-editor';

vi.mock(import('@/data/user'), async (importOriginal) => ({
	...(await importOriginal()),
	useExperience: () => ({ level: 'advanced', isBeginner: false, isAdvanced: true, atLeast: () => true }),
}));

const DIRECTORY = 'C:/servers/Survival';
const NOTCH = '069a79f4-44e9-4726-a5be-fca90e38aaf5';
const JEB = '853c80ef-3c37-49fd-aa49-938b674adae6';

const server = (): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), { id: 'srv', file: 'server.jar', directory: DIRECTORY }),
	status: 'online',
});

const definition = (fileName: string) => {
	const found = getManagedServerConfigFileDefinitions('plugin', 'paper').find((entry) => entry.fileName === fileName);
	if (!found) throw new Error(`${fileName} definition missing`);
	return found;
};

const OPS = JSON.stringify([
	{ uuid: NOTCH, name: 'Notch', level: 2, bypassesPlayerLimit: false },
	{ uuid: JEB, name: 'jeb_', level: 4, bypassesPlayerLimit: false },
]);

let pending: PendingSettings;

beforeEach(() => {
	pending = { count: 0 };
	mockInvoke('get_pending_settings', () => pending);
	mockInvoke('read_managed_server_config_file', (args) => {
		const fileName = (args as { payload: { fileName: string } }).payload.fileName;
		const content = fileName === 'ops.json' ? OPS : fileName === 'bukkit.yml' ? 'settings: {}\n' : '';
		return { fileName, content, warning: null };
	});
});

const renderWithPending = (ui: React.ReactNode) =>
	render(
		<MemoryRouter>
			<PendingSettingsProvider server={server()}>{ui}</PendingSettingsProvider>
			<Toaster />
		</MemoryRouter>,
	);

const rowOf = (name: string) => {
	const input = screen.getByDisplayValue(name);
	const row = input.closest('tr');
	if (!row) throw new Error(`no row for ${name}`);
	return row;
};

describe('pending config files', () => {
	it('marks the player list rows with a staged change, and the file', async () => {
		pending = {
			count: 1,
			files: {
				'ops.json': {
					kind: 'rows',
					rows: { [NOTCH]: { change: 'update', uuid: NOTCH, name: 'Notch', values: { level: 2 } } },
				},
			},
		};
		renderWithPending(<JsonArrayConfigFileEditor serverDirectory={DIRECTORY} definition={definition('ops.json')} />);

		await vi.waitFor(() => expect(within(rowOf('Notch')).getByText('Pending')).toBeInTheDocument());
		expect(within(rowOf('jeb_')).queryByText('Pending')).not.toBeInTheDocument();
		// One in the header for the file, one on Notch's row.
		expect(screen.getAllByText('Pending')).toHaveLength(2);
	});

	it('marks a whole staged file in its header', async () => {
		pending = {
			count: 1,
			files: { 'bukkit.yml': { kind: 'text', content: 'settings: {}\n', baseHash: 'abc' } },
		};
		renderWithPending(<PlainTextConfigFileEditor serverDirectory={DIRECTORY} definition={definition('bukkit.yml')} />);

		expect(await screen.findByText('Pending')).toBeInTheDocument();
	});

	it('saves a player list while the server runs, and says so when the server took it live', async () => {
		renderWithPending(<JsonArrayConfigFileEditor serverDirectory={DIRECTORY} definition={definition('ops.json')} />);
		await vi.waitFor(() => expect(screen.getByRole('button', { name: 'Add player' })).toBeEnabled());
		expect(screen.queryByText('Pending')).not.toBeInTheDocument();
		// The backend sent `deop jeb_`: nothing was staged.
		mockInvoke('write_managed_server_config_file', (args) => ({
			fileName: 'ops.json',
			content: (args as { payload: { content: string } }).payload.content,
			warning: null,
			staged: false,
		}));

		fireEvent.click(screen.getByRole('button', { name: 'Remove jeb_' }));
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));

		expect(await screen.findByText('ops.json saved.')).toBeInTheDocument();
		const write = invokeMock.mock.calls.find(([command]) => command === 'write_managed_server_config_file');
		const payload = (write?.[1] as { payload: { content: string; loadedContent: string } }).payload;
		expect(JSON.parse(payload.content)).toEqual([{ uuid: NOTCH, name: 'Notch', level: 2, bypassesPlayerLimit: false }]);
		// The backend diffs against what the editor loaded to pick the commands.
		expect(payload.loadedContent).toBe(OPS);
	});

	it('says a player list change applies on the next start when part of it was staged', async () => {
		renderWithPending(<JsonArrayConfigFileEditor serverDirectory={DIRECTORY} definition={definition('ops.json')} />);
		await vi.waitFor(() => expect(screen.getByRole('button', { name: 'Add player' })).toBeEnabled());
		mockInvoke('write_managed_server_config_file', (args) => ({
			fileName: 'ops.json',
			content: (args as { payload: { content: string } }).payload.content,
			warning: null,
			staged: true,
		}));

		fireEvent.change(within(rowOf('jeb_')).getByRole('spinbutton'), { target: { value: '1' } });
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));

		expect(await screen.findByText('Saved. Applies on the next start.')).toBeInTheDocument();
	});
});
