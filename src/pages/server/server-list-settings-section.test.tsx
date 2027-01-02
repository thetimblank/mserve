import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { toast, Toaster } from 'sonner';

import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import { createProvider } from '@/lib/server-provider';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { ServerListSettingsSection } from './server-list-settings-section';

vi.mock(import('@/data/user'), async (importOriginal) => ({
	...(await importOriginal()),
	useExperience: () => ({ level: 'advanced', isBeginner: false, isAdvanced: true, atLeast: () => true }),
	useReducedMotionSetting: () => true,
}));
vi.mock('@tauri-apps/api/webview', () => ({
	getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));

/** A `\uXXXX` properties escape, spelled out. */
const escape = (hex: string) => `\\u${hex}`;
const SECTION = '\u{a7}';

const makeServer = (over: Partial<Server> = {}): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), {
		id: 'srv',
		file: 'server.jar',
		directory: 'C:/servers/Survival',
	}),
	...over,
});

const mockPropertiesFile = (exists: boolean) =>
	mockInvoke('scan_managed_server_config_files', () => [{ fileName: 'server.properties', exists }]);

const renderSection = (server: Server, disabled = false) =>
	render(
		<>
			<ServerListSettingsSection server={server} disabled={disabled} />
			<Toaster />
		</>,
	);

describe('ServerListSettingsSection', () => {
	it('loads the MOTD from server.properties and the current icon', async () => {
		mockPropertiesFile(true);
		mockInvoke('read_managed_server_config_file', () => ({
			fileName: 'server.properties',
			content: `server-port=25565\nmotd=${escape('00A7')}aHello\\nWorld\n`,
		}));
		mockInvoke('get_server_icon', () => 'data:image/png;base64,AAAA');

		renderSection(makeServer());

		const firstLine = await screen.findByRole('textbox', { name: 'Message (MOTD) line 1' });
		await waitFor(() => expect(firstLine).toHaveTextContent('Hello'));
		expect(screen.getByRole('textbox', { name: 'Message (MOTD) line 2' })).toHaveTextContent('World');
		// The server name sits above the message, like in the multiplayer list.
		expect(screen.getByText('Survival')).toBeInTheDocument();
		await waitFor(() =>
			expect(screen.getByRole('button', { name: 'Change server icon' }).querySelector('img')).toHaveAttribute(
				'src',
				'data:image/png;base64,AAAA',
			),
		);
	});

	it('saves an edited MOTD back through apply_server_properties', async () => {
		mockPropertiesFile(true);
		mockInvoke('read_managed_server_config_file', () => ({
			fileName: 'server.properties',
			content: `motd=${escape('00A7')}aHello\\nWorld\n`,
		}));
		mockInvoke('get_server_icon', () => null);
		mockInvoke('apply_server_properties', () => undefined);

		renderSection(makeServer());
		await screen.findByRole('textbox', { name: 'Message (MOTD) line 1' });

		fireEvent.click(screen.getByRole('radio', { name: /Source/ }));
		const sourceLine = await screen.findByRole('textbox', { name: 'Message (MOTD) source line 1' });
		await waitFor(() => expect(sourceLine).toHaveValue(`${SECTION}aHello`));
		fireEvent.change(sourceLine, { target: { value: `${SECTION}aHi` } });

		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith('apply_server_properties', {
				payload: {
					directory: 'C:/servers/Survival',
					updates: [{ key: 'motd', value: `${escape('00A7')}aHi${escape('00A7')}r\\nWorld` }],
				},
			}),
		);
	});

	it('treats a server that never started (no server.properties) as an empty MOTD', async () => {
		mockPropertiesFile(false);
		mockInvoke('get_server_icon', () => null);

		renderSection(makeServer());

		const firstLine = await screen.findByRole('textbox', { name: 'Message (MOTD) line 1' });
		await waitFor(() => expect(firstLine).toHaveAttribute('contenteditable', 'true'));
		expect(firstLine).toHaveTextContent('');
		expect(screen.getByRole('button', { name: 'Add a server icon' })).toBeInTheDocument();
		expect(invokeMock).not.toHaveBeenCalledWith('read_managed_server_config_file', expect.anything());
	});

	it('keeps the editor locked when an existing server.properties cannot be read', async () => {
		mockPropertiesFile(true);
		mockInvoke('read_managed_server_config_file', () => {
			throw 'stream did not contain valid UTF-8';
		});
		mockInvoke('get_server_icon', () => null);

		renderSection(makeServer());

		expect(await screen.findByText(/stream did not contain valid UTF-8/)).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: 'Message (MOTD) line 1' })).toHaveAttribute(
			'contenteditable',
			'false',
		);
	});

	it('has one place for the icon: the tile in the preview, no separate row', async () => {
		mockPropertiesFile(true);
		mockInvoke('read_managed_server_config_file', () => ({ fileName: 'server.properties', content: 'motd=Hi\n' }));
		mockInvoke('get_server_icon', () => null);

		renderSection(makeServer());

		expect(await screen.findByRole('button', { name: 'Add a server icon' })).toBeEnabled();
		expect(screen.queryByRole('button', { name: /Choose image/ })).not.toBeInTheDocument();
		expect(screen.queryByText('Server icon')).not.toBeInTheDocument();
	});
});

type WrittenConfigFile = { fileName: string; content: string; loadedContent: string | null };

/** Records the auto-save of the next edit; the returned function waits for it and gives the file written. */
const captureWrite = () => {
	const writes: WrittenConfigFile[] = [];
	mockInvoke('write_managed_server_config_file', (args) => {
		const { payload } = args as { payload: WrittenConfigFile };
		writes.push(payload);
		return { fileName: payload.fileName, content: payload.content, warning: null };
	});
	return async () => {
		await waitFor(() => expect(writes).toHaveLength(1));
		return writes[0];
	};
};

/** Switches to source mode and replaces the first line. */
const editFirstSourceLine = async (expected: string, next: string) => {
	fireEvent.click(screen.getByRole('radio', { name: /Source/ }));
	const sourceLine = await screen.findByRole('textbox', { name: 'Message (MOTD) source line 1' });
	await waitFor(() => expect(sourceLine).toHaveValue(expected));
	fireEvent.change(sourceLine, { target: { value: next } });
};

describe('ServerListSettingsSection on a Velocity proxy', () => {
	const VELOCITY_TOML = [
		'# Velocity config',
		'bind = "0.0.0.0:25565"',
		'# What players see',
		'motd = "<#09add3>A Velocity Server"',
		'',
		'[servers]',
		'lobby = "127.0.0.1:30066"',
		'',
	].join('\n');

	const mockVelocity = (exists = true) => {
		mockInvoke('scan_managed_server_config_files', () => [{ fileName: 'velocity.toml', exists }]);
		mockInvoke('read_managed_server_config_file', () => ({ fileName: 'velocity.toml', content: VELOCITY_TOML }));
		mockInvoke('get_server_icon', () => null);
	};

	it('edits the MOTD in MiniMessage and saves only that line of velocity.toml', async () => {
		mockVelocity();
		renderSection(makeServer({ provider: createProvider('velocity') }));

		const firstLine = await screen.findByRole('textbox', { name: 'Message (MOTD) line 1' });
		await waitFor(() => expect(firstLine).toHaveTextContent('A Velocity Server'));
		expect(screen.getByText(/saved to velocity\.toml in MiniMessage format/)).toBeInTheDocument();

		const nextWrite = captureWrite();
		await editFirstSourceLine('<#09add3>A Velocity Server', '<red>Hello');
		const written = await nextWrite();

		expect(written.fileName).toBe('velocity.toml');
		expect(written.loadedContent).toBe(VELOCITY_TOML);
		expect(written.content).toBe(VELOCITY_TOML.replace('"<#09add3>A Velocity Server"', '"<red>Hello"'));
		expect(invokeMock).not.toHaveBeenCalledWith('apply_server_properties', expect.anything());
	});

	it('shows the warning of a save that kept a changed velocity.toml as a backup (BUG-125)', async () => {
		const warning = vi.spyOn(toast, 'warning');
		mockVelocity();
		mockInvoke('write_managed_server_config_file', (args) => ({
			fileName: 'velocity.toml',
			content: (args as { payload: WrittenConfigFile }).payload.content,
			warning: 'Kept as velocity.toml.bak.',
		}));
		renderSection(makeServer({ provider: createProvider('velocity') }));

		await editFirstSourceLine('<#09add3>A Velocity Server', '<red>Hello');

		await waitFor(() => expect(warning).toHaveBeenCalledWith('Kept as velocity.toml.bak.'));
		warning.mockRestore();
	});

	it('locks the MOTD until the proxy wrote velocity.toml, but the icon already works', async () => {
		mockVelocity(false);
		renderSection(makeServer({ provider: createProvider('velocity') }));

		expect(await screen.findByText(/Start the proxy once so it creates velocity\.toml/)).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: 'Message (MOTD) line 1' })).toHaveAttribute(
			'contenteditable',
			'false',
		);
		expect(screen.getByRole('button', { name: 'Add a server icon' })).toBeEnabled();
		expect(invokeMock).not.toHaveBeenCalledWith('read_managed_server_config_file', expect.anything());
	});
});

describe('ServerListSettingsSection on a BungeeCord proxy', () => {
	const CONFIG_YML = [
		'listeners:',
		'- query_port: 25577',
		"  motd: '&1Another Bungee server'",
		'  host: 0.0.0.0:25577',
		'- query_port: 25578',
		"  motd: '&1Second'",
		'  host: 0.0.0.0:25578',
		'timeout: 30000',
		'',
	].join('\r\n');

	it('edits the MOTD with & codes and writes it to every listener in config.yml', async () => {
		mockInvoke('scan_managed_server_config_files', () => [{ fileName: 'config.yml', exists: true }]);
		mockInvoke('read_managed_server_config_file', () => ({ fileName: 'config.yml', content: CONFIG_YML }));
		mockInvoke('get_server_icon', () => null);

		renderSection(makeServer({ provider: createProvider('bungeecord') }));

		const firstLine = await screen.findByRole('textbox', { name: 'Message (MOTD) line 1' });
		await waitFor(() => expect(firstLine).toHaveTextContent('Another Bungee server'));
		expect(screen.getByText(/This proxy has 2 listeners in config\.yml/)).toBeInTheDocument();

		const nextWrite = captureWrite();
		await editFirstSourceLine(`${SECTION}1Another Bungee server`, `${SECTION}aHi & bye`);
		const written = await nextWrite();

		expect(written.fileName).toBe('config.yml');
		expect(written.content).toBe(
			CONFIG_YML.replace("'&1Another Bungee server'", "'&aHi & bye'").replace("'&1Second'", "'&aHi & bye'"),
		);
	});

	it('shows why it cannot edit a config.yml layout it would not patch safely', async () => {
		mockInvoke('scan_managed_server_config_files', () => [{ fileName: 'config.yml', exists: true }]);
		mockInvoke('read_managed_server_config_file', () => ({
			fileName: 'config.yml',
			content: 'listeners: [{motd: hi, host: x}]\n',
		}));
		mockInvoke('get_server_icon', () => null);

		renderSection(makeServer({ provider: createProvider('bungeecord') }));

		expect(await screen.findByText(/cannot edit the message in this config\.yml safely/)).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: 'Message (MOTD) line 1' })).toHaveAttribute(
			'contenteditable',
			'false',
		);
	});
});
