import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { openMenu } from '@/test/radix-menu';
import { getJoinPrompts, noteJoinPromptLine, resetJoinPrompts } from '@/lib/join-prompt-store';
import type { OnlinePlayers } from '@/lib/player-actions';
import { toast } from 'sonner';
import ServerPlayersPanel from './server-players-panel';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const DIR = 'C:/servers/a';

const players = (overrides: Partial<OnlinePlayers> = {}): OnlinePlayers => ({
	online: 1,
	max: 20,
	players: [{ name: 'Alex', isOp: false, isWhitelisted: true }],
	keepInventory: false,
	keepInventoryRule: 'keepInventory',
	banned: [],
	ipBans: [],
	...overrides,
});

const renderPanel = (whitelistJoinPrompt?: 'until-handled' | 'auto-hide' | 'off') =>
	render(
		<MemoryRouter>
			<ServerPlayersPanel
				directory={DIR}
				serverId='srv-a'
				whitelistJoinPrompt={whitelistJoinPrompt}
				minecraftVersion='1.21.4'
				playersOnline={1}
				isBusy={false}
			/>
		</MemoryRouter>,
	);

const commandsSent = (name: string) => invokeMock.mock.calls.filter(([command]) => command === name);

afterEach(() => {
	resetJoinPrompts();
	vi.clearAllMocks();
});

describe('ServerPlayersPanel banned list', () => {
	it('lists name bans and IP bans together, IPs blurred until revealed', async () => {
		mockInvoke('get_online_players', () =>
			players({ banned: ['Griefer'], ipBans: [{ ip: '10.0.0.9' }, { ip: '10.0.0.2', name: 'Steve' }] }),
		);
		renderPanel();

		expect(await screen.findByText('Griefer')).toBeInTheDocument();
		expect(screen.getByText('Steve · IP banned')).toBeInTheDocument();
		expect(screen.getAllByText('IP address hidden')).toHaveLength(2);

		fireEvent.click(screen.getByRole('button', { name: 'Show IP addresses' }));
		expect(screen.getByText('10.0.0.9')).toBeInTheDocument();
		expect(screen.queryByText('IP address hidden')).toBeNull();
	});

	it('unbans an IP with pardon_player_ip and a name with pardon', async () => {
		mockInvoke('get_online_players', () => players({ banned: ['Griefer'], ipBans: [{ ip: '10.0.0.2', name: 'Steve' }] }));
		renderPanel();

		const ipRow = (await screen.findByText('Steve · IP banned')).closest('li')!;
		fireEvent.click(within(ipRow).getByRole('button', { name: 'Unban' }));
		await waitFor(() => expect(commandsSent('pardon_player_ip')).toHaveLength(1));
		expect(commandsSent('pardon_player_ip')[0][1]).toEqual({ directory: DIR, ip: '10.0.0.2' });

		const nameRow = screen.getByText('Griefer').closest('li')!;
		fireEvent.click(within(nameRow).getByRole('button', { name: 'Unban' }));
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toContainEqual({
				directory: DIR,
				command: 'pardon Griefer',
			}),
		);
	});

	it('bans a player IP after the confirm dialog', async () => {
		mockInvoke('get_online_players', () => players());
		mockInvoke('ban_player_ip', () => ['10.0.0.2']);
		renderPanel();

		const menu = openMenu(await screen.findByRole('button', { name: 'Actions for Alex' }));
		fireEvent.click(within(menu).getByRole('menuitem', { name: 'Ban IP' }));
		const dialog = await screen.findByRole('alertdialog');
		expect(within(dialog).getByText("Ban Alex's IP address?")).toBeInTheDocument();
		expect(commandsSent('ban_player_ip')).toEqual([]);

		fireEvent.click(within(dialog).getByRole('button', { name: 'Ban IP' }));
		await waitFor(() => expect(commandsSent('ban_player_ip')).toHaveLength(1));
		expect(commandsSent('ban_player_ip')[0][1]).toEqual({ directory: DIR, player: 'Alex' });
		await waitFor(() => expect(toast.success).toHaveBeenCalledWith("Banned Alex's IP address."));
	});

	it('says so when the ban added no new address', async () => {
		mockInvoke('get_online_players', () => players());
		mockInvoke('ban_player_ip', () => []);
		renderPanel();

		const menu = openMenu(await screen.findByRole('button', { name: 'Actions for Alex' }));
		fireEvent.click(within(menu).getByRole('menuitem', { name: 'Ban IP' }));
		fireEvent.click(within(await screen.findByRole('alertdialog')).getByRole('button', { name: 'Ban IP' }));

		await waitFor(() => expect(toast.info).toHaveBeenCalledWith(expect.stringContaining('may already be banned')));
		expect(toast.success).not.toHaveBeenCalled();
	});
});

describe('ServerPlayersPanel join prompt', () => {
	const attempt = (player: string) =>
		`[stdout] [12:00:01 INFO]: Disconnecting ${player} (/10.0.0.2:51234): You are not whitelisted on this server!`;

	it('shows the attempt as it arrives, pulsing, with a whitelist link', async () => {
		mockInvoke('get_online_players', () => players());
		renderPanel();
		await screen.findByText('Alex');

		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		});

		const row = screen.getByText(/tried to join \(not whitelisted\)/).closest('li')!;
		expect(within(row).getByText('Steve')).toBeInTheDocument();
		expect(within(row).getByTestId('join-prompt-pulse')).toHaveClass('motion-safe:animate-pulse');
		expect(within(row).getByRole('link', { name: 'Whitelist' })).toHaveAttribute(
			'href',
			'/servers/srv-a/settings#whitelist-json',
		);
	});

	it('adds the player to the whitelist and clears the row', async () => {
		mockInvoke('get_online_players', () => players());
		renderPanel();
		await screen.findByText('Alex');
		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		});

		fireEvent.click(screen.getByRole('button', { name: 'Add to whitelist' }));

		await waitFor(() => expect(getJoinPrompts(DIR)).toEqual([]));
		expect(commandsSent('send_server_command').map(([, args]) => args)).toContainEqual({
			directory: DIR,
			command: 'whitelist add Steve',
		});
		expect(screen.queryByText(/tried to join/)).toBeNull();
	});

	it('dismisses the row with the x', async () => {
		mockInvoke('get_online_players', () => players());
		renderPanel();
		await screen.findByText('Alex');
		act(() => {
			noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		});

		fireEvent.click(screen.getByRole('button', { name: 'Dismiss Steve' }));

		expect(screen.queryByText(/tried to join/)).toBeNull();
		expect(commandsSent('send_server_command')).toEqual([]);
	});

	it('shows nothing while the setting is off', async () => {
		mockInvoke('get_online_players', () => players());
		noteJoinPromptLine(DIR, attempt('Steve'), 'until-handled');
		renderPanel('off');
		await screen.findByText('Alex');
		expect(screen.queryByText(/tried to join/)).toBeNull();
	});
});
