import { fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { Toaster } from 'sonner';
import { describe, expect, it, vi } from 'vitest';

import type { ResolvedPlayerProfile } from '@/lib/player-profiles-service';
import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import JsonArrayConfigFileEditor from './json-array-editor';

vi.mock(import('@/data/user'), async (importOriginal) => ({
	...(await importOriginal()),
	useExperience: () => ({ level: 'standard', isBeginner: false, isAdvanced: false, atLeast: () => true }),
}));

const NOTCH_UUID = '069a79f4-44e9-4726-a5be-fca90e38aaf5';

const definition = (fileName: string) => {
	const found = getManagedServerConfigFileDefinitions('plugin', 'paper').find(
		(entry) => entry.fileName === fileName,
	);
	if (!found) throw new Error(`${fileName} definition missing`);
	return found;
};

const renderEditor = async (
	fileName: string,
	content: string,
	{ properties = '', profiles }: { properties?: string; profiles?: (names: string[]) => ResolvedPlayerProfile[] } = {},
) => {
	mockInvoke('read_managed_server_config_file', (args) => {
		const requested = (args as { payload: { fileName: string } }).payload.fileName;
		return { fileName: requested, content: requested === 'server.properties' ? properties : content, warning: null };
	});
	if (profiles) {
		mockInvoke('resolve_player_profiles', (args) => profiles((args as { names: string[] }).names));
	}
	render(
		<MemoryRouter>
			<JsonArrayConfigFileEditor serverDirectory='C:/servers/Survival' definition={definition(fileName)} />
			<Toaster />
		</MemoryRouter>,
	);
	await vi.waitFor(() => expect(screen.getByRole('button', { name: /Add (player|IP)/ })).toBeEnabled());
};

/** Clicks Save in the unsaved-changes toast and returns the records written. */
const save = async () => {
	let written = '';
	mockInvoke('write_managed_server_config_file', (args) => {
		written = (args as { payload: { content: string } }).payload.content;
		return { fileName: 'x', content: written, warning: null };
	});
	fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));
	await vi.waitFor(() => expect(written).not.toBe(''));
	return JSON.parse(written) as Record<string, unknown>[];
};

const found = (name: string, uuid: string): ResolvedPlayerProfile => ({
	query: name,
	status: 'found',
	name,
	uuid,
	source: 'mojang',
	error: null,
});

describe('player list tables: add by name', () => {
	it('adds an op by name with the server op level, and fills in the UUID and canonical name on save', async () => {
		await renderEditor('ops.json', '[]', {
			properties: 'op-permission-level=2\n',
			profiles: (names) => names.map(() => found('Notch', NOTCH_UUID)),
		});

		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		await vi.waitFor(() => expect(screen.getByRole('spinbutton', { name: /Level/ })).toHaveValue(2));
		expect(screen.getByRole('checkbox', { name: /Bypasses the player limit/ })).not.toBeChecked();

		fireEvent.change(screen.getByPlaceholderText('Player name'), { target: { value: 'notch' } });
		const records = await save();

		expect(invokeMock).toHaveBeenCalledWith('resolve_player_profiles', {
			directory: 'C:/servers/Survival',
			names: ['notch'],
		});
		expect(records).toEqual([{ uuid: NOTCH_UUID, name: 'Notch', level: 2, bypassesPlayerLimit: false }]);
	});

	it('fills in the vanilla ban fields for a new ban', async () => {
		await renderEditor('banned-players.json', '[]', {
			profiles: (names) => names.map(() => found('Griefer', NOTCH_UUID)),
		});

		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		expect(screen.getByDisplayValue('Banned by an operator.')).toBeInTheDocument();
		expect(screen.getByDisplayValue('forever')).toBeInTheDocument();
		fireEvent.change(screen.getByPlaceholderText('Player name'), { target: { value: 'Griefer' } });
		const [record] = await save();

		expect(record).toMatchObject({
			uuid: NOTCH_UUID,
			name: 'Griefer',
			source: 'mserve',
			expires: 'forever',
			reason: 'Banned by an operator.',
		});
		expect(String(record.created)).toMatch(/^\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2} [+-]\d{4}$/);
	});

	it('shows an unknown name as an inline row error and does not save', async () => {
		await renderEditor('whitelist.json', '[]', {
			profiles: (names) =>
				names.map((name) => ({
					query: name,
					status: 'unknown',
					name: null,
					uuid: null,
					source: null,
					error: `No Minecraft account named ${name}.`,
				})),
		});

		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		const nameInput = screen.getByPlaceholderText('Player name');
		fireEvent.change(nameInput, { target: { value: 'nobody_here' } });
		fireEvent.click(await screen.findByRole('button', { name: 'Save file' }));

		const alert = await screen.findByRole('alert');
		expect(alert).toHaveTextContent('No Minecraft account named nobody_here.');
		expect(nameInput).toHaveAttribute('aria-invalid', 'true');
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());

		// Editing the name clears the row's error.
		fireEvent.change(nameInput, { target: { value: 'Notch' } });
		expect(screen.queryByRole('alert')).not.toBeInTheDocument();
	});

	it('does not look up rows that already have a UUID', async () => {
		await renderEditor('whitelist.json', JSON.stringify([{ uuid: NOTCH_UUID, name: 'Notch' }]), {
			profiles: () => [],
		});
		fireEvent.click(screen.getByRole('button', { name: 'Show details for Notch' }));
		fireEvent.change(screen.getByLabelText('UUID'), { target: { value: NOTCH_UUID.toUpperCase() } });
		await save();
		expect(invokeMock).not.toHaveBeenCalledWith('resolve_player_profiles', expect.anything());
	});
});

describe('player list tables: layout', () => {
	const BANS = JSON.stringify([
		{
			uuid: NOTCH_UUID,
			name: 'Notch',
			created: '2024-01-01 10:00:00 +0000',
			source: 'Server',
			expires: 'forever',
			reason: 'Testing',
		},
	]);

	it('shows key columns only, with UUID, Created and Source in the expandable row', async () => {
		await renderEditor('banned-players.json', BANS);

		const headers = screen.getAllByRole('columnheader').map((header) => header.textContent?.trim());
		expect(headers).toEqual(['Details', 'Name', 'Reason', 'Expires', 'Actions']);
		expect(screen.queryByDisplayValue(NOTCH_UUID)).not.toBeInTheDocument();

		const toggle = screen.getByRole('button', { name: 'Show details for Notch' });
		expect(toggle).toHaveAttribute('aria-expanded', 'false');
		fireEvent.click(toggle);
		expect(screen.getByRole('button', { name: 'Hide details for Notch' })).toHaveAttribute('aria-expanded', 'true');

		const uuid = screen.getByLabelText('UUID');
		expect(uuid).toHaveValue(NOTCH_UUID);
		expect(uuid).toHaveClass('font-mono');
		expect(screen.getByRole('button', { name: 'Copy UUID' })).toBeEnabled();
		expect(screen.getByLabelText('Created')).toHaveValue('2024-01-01 10:00:00 +0000');
		expect(screen.getByLabelText('Source')).toHaveValue('Server');
	});

	it('uses a fixed-layout table without a horizontal scroll container', async () => {
		await renderEditor('banned-players.json', BANS);
		const container = screen.getByTestId('json-table');
		expect(container).not.toHaveClass('overflow-x-auto');
		expect(within(container).getByRole('table')).toHaveClass('table-fixed', 'w-full');
		for (const name of ['Name', 'Reason', 'Expires']) {
			expect(screen.getByRole('columnheader', { name })).toHaveClass('whitespace-nowrap');
		}
	});

	it('gives ops a short Bypass limit header with a tooltip, and an input-height checkbox cell', async () => {
		await renderEditor('ops.json', JSON.stringify([{ uuid: NOTCH_UUID, name: 'Notch', level: 4, bypassesPlayerLimit: true }]));

		expect(screen.getByRole('columnheader', { name: 'Bypass limit' })).toBeInTheDocument();
		const checkbox = screen.getByRole('checkbox', { name: /Bypasses the player limit/ });
		expect(checkbox).toBeChecked();
		expect(checkbox.closest('label')).toHaveClass('h-9');
		fireEvent.click(checkbox.closest('label')!);
		expect(checkbox).not.toBeChecked();
	});

	it('removes a row with a labelled icon button', async () => {
		await renderEditor('whitelist.json', JSON.stringify([{ uuid: NOTCH_UUID, name: 'Notch' }]));

		const remove = screen.getByRole('button', { name: 'Remove Notch' });
		expect(remove).not.toHaveTextContent('Remove');
		fireEvent.click(remove);
		expect(screen.queryByDisplayValue('Notch')).not.toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Mass remove' })).toBeInTheDocument();
	});
});

describe('banned-ips.json', () => {
	const IPS = JSON.stringify([
		{ ip: '203.0.113.7', created: '2024-01-01 10:00:00 +0000', source: 'Server', expires: 'forever', reason: 'Spam' },
	]);

	it('blurs IPs until revealed, and the reveal resets on the next visit', async () => {
		await renderEditor('banned-ips.json', IPS);

		expect(screen.queryByDisplayValue('203.0.113.7')).not.toBeInTheDocument();
		expect(screen.getByText('IP address hidden')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Remove this IP ban' })).toBeInTheDocument();

		const toggle = screen.getByRole('button', { name: 'Show IP addresses' });
		expect(toggle).toHaveAttribute('aria-pressed', 'false');
		fireEvent.click(toggle);
		expect(screen.getByDisplayValue('203.0.113.7')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Hide IP addresses' })).toHaveAttribute('aria-pressed', 'true');

		const headers = screen.getAllByRole('columnheader').map((header) => header.textContent?.trim());
		expect(headers).toEqual(['Details', 'IP', 'Reason', 'Expires', 'Actions']);
	});

	it('does not blur an IP being added, and never looks names up', async () => {
		await renderEditor('banned-ips.json', IPS);
		fireEvent.click(screen.getByRole('button', { name: 'Add IP' }));
		fireEvent.change(screen.getByPlaceholderText('IP address'), { target: { value: '198.51.100.1' } });
		const records = await save();
		expect(records[1]).toMatchObject({ ip: '198.51.100.1', source: 'mserve', reason: 'Banned by an operator.' });
		expect(invokeMock).not.toHaveBeenCalledWith('resolve_player_profiles', expect.anything());
	});
});
