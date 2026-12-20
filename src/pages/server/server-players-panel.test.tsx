import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { openMenu } from '@/test/radix-menu';
import { getJoinPrompts, noteJoinPromptLine, resetJoinPrompts } from '@/lib/join-prompt-store';
import type { OnlinePlayers } from '@/lib/player-actions';
import { resetToyboxStore } from '@/lib/toybox/toybox-store';
import { toast } from 'sonner';
import ServerPlayersPanel from './server-players-panel';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const DIR = 'C:/servers/a';

const players = (overrides: Partial<OnlinePlayers> = {}): OnlinePlayers => ({
	online: 1,
	max: 20,
	players: [{ name: 'Alex', isOp: false, isWhitelisted: true }],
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
	resetToyboxStore();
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

describe('ServerPlayersPanel pinned Toybox actions', () => {
	it('shows the default pins when none are stored', async () => {
		mockInvoke('get_online_players', () => players());
		renderPanel();

		expect(await screen.findByText('Toybox - World')).toBeInTheDocument();
		for (const label of ['Day', 'Night', 'Clear weather', 'Save world']) {
			expect(screen.getByRole('button', { name: label })).toBeInTheDocument();
		}
		expect(screen.getByLabelText('Keep items after dying')).toBeInTheDocument();
		expect(screen.getByRole('textbox', { name: 'Message to broadcast' })).toBeInTheDocument();

		const menu = openMenu(screen.getByRole('button', { name: 'Actions for Alex' }));
		for (const label of ['Make operator', 'Game mode', 'Heal', 'Strike with lightning', 'Kick', 'Ban', 'Ban IP']) {
			expect(within(menu).getByRole('menuitem', { name: label })).toBeInTheDocument();
		}
		// Alex is already whitelisted.
		expect(within(menu).queryByRole('menuitem', { name: 'Add to whitelist' })).toBeNull();
	});

	it('renders only the stored pins', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['time-night', 'kick'] }));
		mockInvoke('get_online_players', () => players());
		renderPanel();

		expect(await screen.findByRole('button', { name: 'Night' })).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'Day' })).toBeNull();
		expect(screen.queryByRole('textbox', { name: 'Message to broadcast' })).toBeNull();

		const menu = openMenu(screen.getByRole('button', { name: 'Actions for Alex' }));
		expect(within(menu).getByRole('menuitem', { name: 'Kick' })).toBeInTheDocument();
		expect(within(menu).queryByRole('menuitem', { name: 'Ban' })).toBeNull();
		expect(within(menu).getByRole('menuitem', { name: 'More in the Toybox' })).toHaveAttribute(
			'href',
			'/servers/srv-a/toybox#players',
		);
	});

	it('disables a pinned action for everyone while no one is online', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['heal-all', 'time-day'] }));
		mockInvoke('get_online_players', () => players({ online: 0, players: [] }));
		renderPanel();

		expect(await screen.findByRole('button', { name: 'Heal everyone' })).toBeDisabled();
		expect(screen.getByText('Actions for everyone work once someone is online.')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Day' })).toBeEnabled();
	});

	it('keeps a pinned action for everyone on when the player list is unknown', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['heal-all'] }));
		mockInvoke('get_online_players', () => {
			throw 'It needs RCON, which is off for this server.';
		});
		renderPanel();

		expect(await screen.findByText(/Could not read the player list/)).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Heal everyone' })).toBeEnabled();
	});

	it('runs a pinned action for everyone once someone is online', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['heal-all'] }));
		mockInvoke('get_online_players', () => players());
		renderPanel();

		await screen.findByText('Alex');
		fireEvent.click(screen.getByRole('button', { name: 'Heal everyone' }));
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toContainEqual({
				directory: DIR,
				command: 'effect give @a instant_health 1 10',
			}),
		);
		expect(screen.queryByText('Actions for everyone work once someone is online.')).toBeNull();
	});

	it('says so when nothing is pinned, with links into the Toybox', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: [] }));
		mockInvoke('get_online_players', () => players());
		renderPanel();

		expect(await screen.findByText(/Nothing pinned/)).toBeInTheDocument();
		expect(screen.getAllByRole('link', { name: 'Open Toybox' }).map((link) => link.getAttribute('href'))).toEqual([
			'/servers/srv-a/toybox#players',
			'/servers/srv-a/toybox#world',
		]);
	});

	it('runs a pinned world action and sets keep inventory', async () => {
		mockInvoke('get_online_players', () => players());
		mockInvoke('get_gamerules', () => ({ keep_inventory: { rule: 'keepInventory', value: false } }));
		renderPanel();

		fireEvent.click(await screen.findByRole('button', { name: 'Clear weather' }));
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toContainEqual({
				directory: DIR,
				command: 'weather clear',
			}),
		);

		// Only the pinned rules are read.
		expect(commandsSent('get_gamerules').map(([, args]) => args)).toContainEqual({
			directory: DIR,
			names: ['keep_inventory'],
		});
		await waitFor(() => expect(screen.getByLabelText('Keep items after dying')).toBeEnabled());
		fireEvent.click(screen.getByLabelText('Keep items after dying'));
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toContainEqual({
				directory: DIR,
				command: 'gamerule keepInventory true',
			}),
		);
	});
});

describe('ServerPlayersPanel pinned custom buttons', () => {
	const saved = (customButtons: unknown[]) => ({
		announcements: [],
		timers: [],
		schedules: [],
		customButtons,
		unsupported: 0,
	});
	const cake = {
		id: 'b1',
		name: 'Cake for all',
		color: 'gold',
		commands: ['give {player} cake'],
		target: 'each',
		confirm: false,
	};
	const home = {
		id: 'b2',
		name: 'Send home',
		color: 'aqua',
		commands: ['/tp {player} 0 80 0', 'say Welcome home {player}'],
		target: 'player',
		confirm: true,
	};

	it('renders a pinned button for each player in the World panel and runs it for everyone online', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['custom:b1'] }));
		mockInvoke('get_server_toybox_schedules', () => saved([cake, home]));
		mockInvoke('get_online_players', () =>
			players({ online: 2, players: [{ name: 'Alex', isOp: false, isWhitelisted: true }, { name: 'Steve', isOp: false, isWhitelisted: true }] }),
		);
		renderPanel();

		const button = await screen.findByRole('button', { name: 'Cake for all' });
		await waitFor(() => expect(button).toBeEnabled());
		expect(within(button).getByTestId('toybox-action-swatch')).toBeInTheDocument();
		// Not pinned: not shown.
		expect(screen.queryByRole('button', { name: 'Send home' })).toBeNull();
		fireEvent.click(button);
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toEqual([
				{ directory: DIR, command: 'give Alex cake' },
				{ directory: DIR, command: 'give Steve cake' },
			]),
		);
	});

	it('puts a pinned button for a picked player in their menu, after its confirm', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['custom:b2'] }));
		mockInvoke('get_server_toybox_schedules', () => saved([cake, home]));
		mockInvoke('get_online_players', () => players());
		renderPanel();

		const trigger = await screen.findByRole('button', { name: 'Actions for Alex' });
		await waitFor(() => expect(commandsSent('get_server_toybox_schedules')).toHaveLength(1));
		const menu = openMenu(trigger);
		fireEvent.click(await within(menu).findByRole('menuitem', { name: 'Send home' }));
		const dialog = await screen.findByRole('alertdialog');
		expect(within(dialog).getByText('Run Send home for Alex?')).toBeInTheDocument();
		fireEvent.click(within(dialog).getByRole('button', { name: 'Run' }));
		await waitFor(() =>
			expect(commandsSent('send_server_command').map(([, args]) => args)).toEqual([
				{ directory: DIR, command: 'tp Alex 0 80 0' },
				{ directory: DIR, command: 'say Welcome home Alex' },
			]),
		);
	});

	it('keeps a pinned button for each player off while the player list is unknown', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['custom:b1'] }));
		mockInvoke('get_server_toybox_schedules', () => saved([cake]));
		mockInvoke('get_online_players', () => {
			throw 'It needs RCON, which is off for this server.';
		});
		renderPanel();

		expect(await screen.findByRole('button', { name: 'Cake for all' })).toBeDisabled();
	});
});
