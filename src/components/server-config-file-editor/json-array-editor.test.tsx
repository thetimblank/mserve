import { act, fireEvent, render, screen, within } from '@testing-library/react';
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

/** Records the next auto-save; the returned function waits for it and gives the records written. */
const captureSave = () => {
	let written = '';
	mockInvoke('write_managed_server_config_file', (args) => {
		written = (args as { payload: { content: string } }).payload.content;
		return { fileName: 'x', content: written, warning: null };
	});
	return async () => {
		await vi.waitFor(() => expect(written).not.toBe(''));
		return JSON.parse(written) as Record<string, unknown>[];
	};
};

/** Types into a row's field, which a new row has focused, then leaves the row. */
const typeAndLeaveRow = (field: HTMLElement, value: string) => {
	expect(field).toHaveFocus();
	fireEvent.change(field, { target: { value } });
	act(() => field.blur());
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

		const written = captureSave();
		const nameInput = screen.getByPlaceholderText('Player name');
		fireEvent.change(nameInput, { target: { value: 'not' } });
		// Still typing: a half-typed name is never looked up or saved.
		expect(invokeMock).not.toHaveBeenCalledWith('resolve_player_profiles', expect.anything());
		typeAndLeaveRow(nameInput, 'notch');
		const records = await written();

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
		const written = captureSave();
		typeAndLeaveRow(screen.getByPlaceholderText('Player name'), 'Griefer');
		const [record] = await written();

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
		typeAndLeaveRow(nameInput, 'nobody_here');

		const alert = await screen.findByRole('alert');
		expect(alert).toHaveTextContent('No Minecraft account named nobody_here.');
		expect(nameInput).toHaveAttribute('aria-invalid', 'true');
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());
		expect(screen.getByText('Not saved')).toBeInTheDocument();

		// Editing the name clears the row's error.
		fireEvent.change(nameInput, { target: { value: 'Notch' } });
		expect(screen.queryByRole('alert')).not.toBeInTheDocument();
	});

	it('keeps what is typed in another row while a name is looked up', async () => {
		await renderEditor('whitelist.json', '[]');
		let finishLookup: (profiles: ResolvedPlayerProfile[]) => void = () => {};
		mockInvoke('resolve_player_profiles', () => new Promise((resolve) => (finishLookup = resolve)));
		const written = captureSave();

		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		typeAndLeaveRow(screen.getByPlaceholderText('Player name'), 'notch');
		await vi.waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith('resolve_player_profiles', expect.anything()),
		);
		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		const second = screen.getAllByPlaceholderText('Player name')[1];
		fireEvent.change(second, { target: { value: 'jeb_' } });
		await act(async () => finishLookup([found('Notch', NOTCH_UUID)]));

		expect(await written()).toEqual([{ uuid: NOTCH_UUID, name: 'Notch' }]);
		expect(screen.getByDisplayValue('Notch')).toBeInTheDocument();
		expect(second).toHaveValue('jeb_');
	});

	it('does not look up rows that already have a UUID', async () => {
		await renderEditor('whitelist.json', JSON.stringify([{ uuid: NOTCH_UUID, name: 'Notch' }]), {
			profiles: () => [],
		});
		fireEvent.click(screen.getByRole('button', { name: 'Show details for Notch' }));
		const written = captureSave();
		fireEvent.change(screen.getByLabelText('UUID'), { target: { value: NOTCH_UUID.toUpperCase() } });
		await written();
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

	it('saves a removed row at once, and keeps an untouched new row as a draft', async () => {
		await renderEditor('whitelist.json', JSON.stringify([{ uuid: NOTCH_UUID, name: 'Notch' }]));

		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		const draftName = () => {
			const fields = screen.getAllByPlaceholderText('Player name');
			return fields[fields.length - 1];
		};
		expect(draftName()).toHaveFocus();
		act(() => draftName().blur());
		// An empty row saves nothing and shows no error.
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());
		expect(screen.queryByRole('alert')).not.toBeInTheDocument();

		const written = captureSave();
		fireEvent.click(screen.getByRole('button', { name: 'Remove Notch' }));
		expect(await written()).toEqual([]);
		// The draft row stays for the user to fill in.
		expect(screen.getAllByPlaceholderText('Player name')).toHaveLength(1);
		expect(draftName()).toHaveValue('');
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
		const written = captureSave();
		typeAndLeaveRow(screen.getByPlaceholderText('IP address'), '198.51.100.1');
		const records = await written();
		expect(records[1]).toMatchObject({ ip: '198.51.100.1', source: 'mserve', reason: 'Banned by an operator.' });
		expect(invokeMock).not.toHaveBeenCalledWith('resolve_player_profiles', expect.anything());
	});
});

describe('ops.json levels (BUG-133)', () => {
	const op = (level: number, bypassesPlayerLimit = false) => ({
		uuid: NOTCH_UUID,
		name: 'Notch',
		level,
		bypassesPlayerLimit,
	});

	it('refuses a level the game does not have, naming the player', async () => {
		await renderEditor('ops.json', JSON.stringify([op(4)]));
		const level = screen.getByRole('spinbutton', { name: /Level/ });
		act(() => level.focus());
		typeAndLeaveRow(level, '9');

		expect(await screen.findByText('Level for Notch must be a whole number from 0 to 4.')).toBeInTheDocument();
		expect(invokeMock).not.toHaveBeenCalledWith('write_managed_server_config_file', expect.anything());
	});

	it('keeps an untouched level from the file when something else in the row is edited', async () => {
		await renderEditor('ops.json', JSON.stringify([op(9)]));
		const written = captureSave();
		fireEvent.click(screen.getByRole('checkbox', { name: /Bypasses the player limit/ }));
		act(() => screen.getByRole('checkbox', { name: /Bypasses the player limit/ }).blur());

		expect(await written()).toEqual([op(9, true)]);
	});

	it('numbers a row as shown when an empty row sits above it', async () => {
		await renderEditor('ops.json', '[]');
		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		fireEvent.click(screen.getByRole('button', { name: 'Add player' }));
		fireEvent.click(screen.getByRole('button', { name: 'Show details for row 2' }));
		const uuid = screen.getByLabelText('UUID');
		act(() => uuid.focus());
		fireEvent.change(uuid, { target: { value: NOTCH_UUID } });
		const level = screen.getByRole('spinbutton', { name: 'Level, row 2' });
		act(() => level.focus());
		typeAndLeaveRow(level, '9');

		expect(await screen.findByText('Level for row 2 must be a whole number from 0 to 4.')).toBeInTheDocument();
	});
});

describe('ops.json values stored as text (BUG-143)', () => {
	const JEB_UUID = '853c80ef-3c37-49fd-aa49-938b674adae6';
	const notch = (level: unknown, bypassesPlayerLimit: unknown = false) => ({
		uuid: NOTCH_UUID,
		name: 'Notch',
		level,
		bypassesPlayerLimit,
	});
	const jeb = (level: unknown, bypassesPlayerLimit: unknown = false) => ({
		uuid: JEB_UUID,
		name: 'jeb_',
		level,
		bypassesPlayerLimit,
	});

	/** Ticks jeb_'s bypass box and returns what was saved. */
	const saveAnUnrelatedEdit = async (records: unknown[]) => {
		await renderEditor('ops.json', JSON.stringify(records));
		const written = captureSave();
		const bypass = screen.getAllByRole('checkbox', { name: /Bypasses the player limit/ })[1];
		fireEvent.click(bypass);
		act(() => bypass.blur());
		return written();
	};

	it('saves every level as a number when one was in quotes', async () => {
		expect(await saveAnUnrelatedEdit([notch('4'), jeb(2)])).toEqual([notch(4), jeb(2, true)]);
	});

	it('writes a level that is not a number back as it was', async () => {
		expect(await saveAnUnrelatedEdit([notch('abc'), jeb(2)])).toEqual([notch('abc'), jeb(2, true)]);
	});

	/** Changes jeb_'s level, leaving both bypass values alone, and returns what was saved. */
	const saveALevelEdit = async (records: unknown[]) => {
		await renderEditor('ops.json', JSON.stringify(records));
		const written = captureSave();
		const level = screen.getByRole('spinbutton', { name: 'Level, jeb_' });
		act(() => level.focus());
		typeAndLeaveRow(level, '3');
		return written();
	};

	it('saves the player limit bypass as a boolean when one was in quotes', async () => {
		expect(await saveALevelEdit([notch(4, 'true'), jeb(2)])).toEqual([notch(4, true), jeb(3)]);
	});

	it('writes a player limit bypass that is not a boolean back as it was', async () => {
		expect(await saveALevelEdit([notch(4, 'yes'), jeb(2)])).toEqual([notch(4, 'yes'), jeb(3)]);
	});
});
