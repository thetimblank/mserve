import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { Server } from '@/data/servers';
import type { OnlinePlayers } from '@/lib/player-actions';
import { DEFAULT_TOYBOX_PINS } from '@/lib/toybox/pins';
import { resetToyboxStore } from '@/lib/toybox/toybox-store';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import ServerToyboxTab, { TOYBOX_OFFLINE_MESSAGE } from './server-toybox-tab';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const DIR = 'C:/servers/a';

const makeServer = (status: Server['status'], version = '1.21.4'): Server =>
	({
		id: 'srv-a',
		name: 'A',
		directory: DIR,
		status,
		provider: { name: 'paper', minecraft_version: version },
		stats: { players_online: 1 },
	}) as unknown as Server;

const players = (): OnlinePlayers => ({
	online: 1,
	max: 20,
	players: [{ name: 'Alex', isOp: false, isWhitelisted: true }],
	banned: [],
	ipBans: [],
});

const twoPlayers = (): OnlinePlayers => ({
	...players(),
	online: 2,
	players: [
		{ name: 'Alex', isOp: false, isWhitelisted: true },
		{ name: 'Bob', isOp: false, isWhitelisted: true },
	],
});

const renderTab = (server: Server, hash = '') =>
	render(
		<MemoryRouter initialEntries={[`/servers/srv-a/toybox${hash}`]}>
			<ServerToyboxTab server={server} isBusy={false} />
		</MemoryRouter>,
	);

const calls = (name: string) => invokeMock.mock.calls.filter(([command]) => command === name).map(([, args]) => args);

beforeEach(() => {
	// Radix's slider (Time of day) measures with ResizeObserver, which jsdom lacks.
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		},
	);
});

afterEach(() => {
	resetToyboxStore();
	vi.clearAllMocks();
	vi.unstubAllGlobals();
});

describe('ServerToyboxTab', () => {
	it('lists every section, in their groups', async () => {
		renderTab(makeServer('online'));
		const nav = screen.getByRole('navigation', { name: 'Settings sections' });
		for (const title of [
			'World',
			'Game rules',
			'Players',
			'Everyone',
			'Messages',
			'Timers & schedules',
			'Fun',
			'Custom buttons',
		]) {
			expect(within(nav).getByRole('button', { name: title })).toBeInTheDocument();
		}
		await waitFor(() => expect(calls('get_server_toybox')).toHaveLength(1));
	});

	it('runs a world action over the shared command path', async () => {
		renderTab(makeServer('online'));
		fireEvent.click(await screen.findByRole('button', { name: 'Day' }));
		await waitFor(() => expect(calls('send_server_command')).toEqual([{ directory: DIR, command: 'time set day' }]));
	});

	it('disables actions while offline but keeps the pins editable', async () => {
		renderTab(makeServer('offline'));
		expect(screen.getByText(TOYBOX_OFFLINE_MESSAGE)).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Day' })).toBeDisabled();

		const pin = screen.getByRole('button', { name: 'Unpin Day from the Overview' });
		await waitFor(() => expect(pin).toBeEnabled());
		expect(pin).toHaveAttribute('aria-pressed', 'true');
		fireEvent.click(pin);

		await waitFor(() => expect(calls('set_server_toybox')).toHaveLength(1));
		expect(calls('set_server_toybox')[0]).toEqual({
			directory: DIR,
			patch: { pins: DEFAULT_TOYBOX_PINS.filter((id) => id !== 'time-day') },
		});
		expect(screen.getByRole('button', { name: 'Pin Day to the Overview' })).toHaveAttribute('aria-pressed', 'false');
		expect(calls('send_server_command')).toEqual([]);
		expect(calls('get_online_players')).toEqual([]);
	});

	it('shows the stored pins', async () => {
		mockInvoke('get_server_toybox', () => ({ pins: ['time-night'] }));
		renderTab(makeServer('offline'));
		expect(await screen.findByRole('button', { name: 'Pin Day to the Overview' })).toBeEnabled();
		expect(screen.getByRole('button', { name: 'Unpin Night from the Overview' })).toBeEnabled();
	});

	it('acts on the picked player from a #players deep link, asking before a ban', async () => {
		mockInvoke('get_online_players', () => players());
		renderTab(makeServer('online'), '#players');

		fireEvent.click(await screen.findByRole('button', { name: 'Kick' }));
		await waitFor(() => expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'kick Alex' }));

		fireEvent.click(screen.getByRole('button', { name: 'Ban' }));
		const dialog = await screen.findByRole('alertdialog');
		expect(within(dialog).getByText('Ban Alex?')).toBeInTheDocument();
		expect(calls('send_server_command')).not.toContainEqual({ directory: DIR, command: 'ban Alex' });
		fireEvent.click(within(dialog).getByRole('button', { name: 'Ban' }));
		await waitFor(() => expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'ban Alex' }));
	});

	it('explains why an action is unavailable', async () => {
		mockInvoke('get_online_players', () => players());
		renderTab(makeServer('online', '1.12.2'), '#players');
		const heal = await screen.findByRole('article', { name: 'Heal' });
		expect(within(heal).getByText('Needs Minecraft 1.13 or newer.')).toBeInTheDocument();
		expect(within(heal).getByRole('button', { name: 'Heal' })).toBeDisabled();
		const whitelist = screen.getByRole('article', { name: 'Add to whitelist' });
		expect(within(whitelist).getByText('Already on the whitelist.')).toBeInTheDocument();
	});

	it('keeps a player who left picked, so an action never lands on someone else', async () => {
		let list = players();
		mockInvoke('get_online_players', () => list);
		const server = makeServer('online');
		const view = renderTab(server, '#players');
		expect(await screen.findByRole('button', { name: 'Kick' })).toBeEnabled();

		list = { ...players(), players: [{ name: 'Bob', isOp: false, isWhitelisted: true }] };
		view.rerender(
			<MemoryRouter initialEntries={['/servers/srv-a/toybox#players']}>
				<ServerToyboxTab server={{ ...server, stats: { ...server.stats, players_online: 2 } } as Server} isBusy={false} />
			</MemoryRouter>,
		);

		expect(await screen.findByText('Alex left the server. Pick another player.')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Kick' })).toBeDisabled();
	});

	it('reads the game rules and sets them by the name the server understood', async () => {
		mockInvoke('get_gamerules', () => ({
			keep_inventory: { rule: 'keepInventory', value: false },
			players_sleeping_percentage: { rule: 'playersSleepingPercentage', value: 100 },
		}));
		renderTab(makeServer('online'), '#game-rules');

		const keep = await screen.findByRole('switch', { name: 'Keep items after dying' });
		await waitFor(() => expect(keep).toBeEnabled());
		expect(keep).not.toBeChecked();
		const [{ names }] = calls('get_gamerules') as [{ names: string[] }];
		expect(names).toEqual([...names].sort());
		expect(names).toEqual(expect.arrayContaining(['keep_inventory', 'players_sleeping_percentage', 'advance_time']));
		// A rule the server didn't answer can't be changed, and the card says so.
		const griefing = screen.getByRole('article', { name: 'Mob griefing' });
		expect(within(griefing).getByRole('button', { name: 'Mob griefing' })).toBeDisabled();
		expect(within(griefing).getByText("The server didn't report this rule.")).toBeInTheDocument();
		expect(within(griefing).queryByText(/^(On|Off)$/)).toBeNull();

		fireEvent.click(keep);
		await waitFor(() =>
			expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'gamerule keepInventory true' }),
		);

		const sleep = screen.getByRole('article', { name: 'Players needed to sleep' });
		const field = within(sleep).getByRole('spinbutton', { name: 'Players needed to sleep' });
		expect(field).toHaveValue(100);
		expect(within(sleep).getByRole('button', { name: 'Set' })).toBeDisabled();
		fireEvent.change(field, { target: { value: '50' } });
		fireEvent.click(within(sleep).getByRole('button', { name: 'Set' }));
		await waitFor(() =>
			expect(calls('send_server_command')).toContainEqual({
				directory: DIR,
				command: 'gamerule playersSleepingPercentage 50',
			}),
		);
		expect(field).toHaveValue(50);
	});

	it('sets the time from a preset or an exact value, and weather for a while', async () => {
		renderTab(makeServer('online', '1.18.2'));
		const time = await screen.findByRole('article', { name: 'Time of day' });
		fireEvent.click(within(time).getByRole('button', { name: 'Time: Noon' }));
		await waitFor(() => expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'time set 6000' }));

		fireEvent.change(within(time).getByRole('textbox', { name: 'Time' }), { target: { value: '24001' } });
		expect(within(time).getByRole('button', { name: 'Set' })).toBeDisabled();
		fireEvent.change(within(time).getByRole('textbox', { name: 'Time' }), { target: { value: '18000' } });
		fireEvent.click(within(time).getByRole('button', { name: 'Set' }));
		await waitFor(() => expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'time set 18000' }));

		const weather = screen.getByRole('article', { name: 'Weather' });
		expect(within(weather).getByRole('combobox', { name: 'Weather' })).toHaveTextContent('Clear');
		// A blank duration is fine (the game decides), and shows no error.
		expect(within(weather).getByRole('button', { name: 'Set' })).toBeEnabled();
		expect(within(weather).queryByText(/A whole number/)).toBeNull();
		fireEvent.change(within(weather).getByRole('textbox', { name: 'Duration' }), { target: { value: '5' } });
		fireEvent.click(within(weather).getByRole('button', { name: 'Set' }));
		// 1.18.2 reads a bare number as seconds.
		await waitFor(() => expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'weather clear 300' }));

		const center = screen.getByRole('article', { name: 'World border center' });
		fireEvent.change(within(center).getByRole('textbox', { name: 'X' }), { target: { value: '-200' } });
		fireEvent.click(within(center).getByRole('button', { name: 'Set' }));
		await waitFor(() =>
			expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'worldborder center -200 0' }),
		);
	});

	it('says why the game rules could not be read', async () => {
		mockInvoke('get_gamerules', () => {
			throw 'It needs RCON, which is off for this server.';
		});
		renderTab(makeServer('online'), '#game-rules');
		expect(
			await screen.findByText('Could not read the game rules. It needs RCON, which is off for this server.'),
		).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Keep items after dying' })).toBeDisabled();
	});

	it('does not read game rules while offline', async () => {
		renderTab(makeServer('offline'), '#game-rules');
		expect(await screen.findByRole('button', { name: 'Keep items after dying' })).toBeDisabled();
		const sleep = screen.getByRole('spinbutton', { name: 'Players needed to sleep' });
		expect(sleep).toBeDisabled();
		expect(sleep).toHaveAttribute('placeholder', '–');
		// The offline notice says why: no card claims a state or repeats a reason.
		expect(screen.queryByText(/Unknown|^On$|^Off$|didn't report/)).toBeNull();
		await waitFor(() => expect(calls('get_server_toybox')).toHaveLength(1));
		expect(calls('get_gamerules')).toEqual([]);
	});

	describe('Players section forms', () => {
		const sent = () => calls('send_server_command');

		it('teleports the picked player to a second player, picked for you', async () => {
			mockInvoke('get_online_players', () => twoPlayers());
			renderTab(makeServer('online'), '#players');
			const card = await screen.findByRole('article', { name: 'Teleport to a player' });
			await waitFor(() => expect(within(card).getByRole('combobox', { name: 'Teleport to' })).toHaveTextContent('Bob'));
			fireEvent.click(within(card).getByRole('button', { name: 'Move' }));
			await waitFor(() => expect(sent()).toContainEqual({ directory: DIR, command: 'tp Alex Bob' }));
		});

		it('keeps a second player who left picked and blocks the teleport', async () => {
			let list = twoPlayers();
			mockInvoke('get_online_players', () => list);
			const server = makeServer('online');
			const view = renderTab(server, '#players');
			const card = await screen.findByRole('article', { name: 'Teleport to a player' });
			await waitFor(() => expect(within(card).getByRole('combobox', { name: 'Teleport to' })).toHaveTextContent('Bob'));

			list = { ...players(), players: [{ name: 'Alex', isOp: false, isWhitelisted: true }] };
			view.rerender(
				<MemoryRouter initialEntries={['/servers/srv-a/toybox#players']}>
					<ServerToyboxTab server={{ ...server, stats: { ...server.stats, players_online: 2 } } as Server} isBusy={false} />
				</MemoryRouter>,
			);

			expect(await within(card).findByText('Bob left the server. Pick another player.')).toBeInTheDocument();
			expect(within(card).getByRole('button', { name: 'Move' })).toBeDisabled();
		});

		it('gives an item only for a valid id and count', async () => {
			mockInvoke('get_online_players', () => players());
			renderTab(makeServer('online'), '#players');
			const card = await screen.findByRole('article', { name: 'Give an item' });
			const give = within(card).getByRole('button', { name: 'Add' });
			expect(give).toBeDisabled();

			fireEvent.change(within(card).getByLabelText('Item id'), { target: { value: ' Diamond ' } });
			fireEvent.change(within(card).getByLabelText('Count'), { target: { value: '3' } });
			expect(give).toBeEnabled();
			fireEvent.click(give);
			await waitFor(() => expect(sent()).toContainEqual({ directory: DIR, command: 'give Alex diamond 3' }));

			fireEvent.change(within(card).getByLabelText('Item id'), { target: { value: 'diamond{x:1}' } });
			expect(give).toBeDisabled();
			fireEvent.change(within(card).getByLabelText('Item id'), { target: { value: 'diamond' } });
			fireEvent.change(within(card).getByLabelText('Count'), { target: { value: '0' } });
			expect(give).toBeDisabled();
		});

		it('suggests only the items that exist on the version', async () => {
			mockInvoke('get_online_players', () => players());
			renderTab(makeServer('online', '1.12.2'), '#players');
			const card = await screen.findByRole('article', { name: 'Give an item' });
			const list = card.querySelector('datalist');
			const ids = Array.from(list?.querySelectorAll('option') ?? []).map((option) => option.getAttribute('value'));
			expect(ids).toContain('diamond');
			expect(ids).toContain('elytra');
			expect(ids).not.toContain('netherite_ingot');
			expect(ids).not.toContain('trident');
		});

		it('teleports to coordinates', async () => {
			mockInvoke('get_online_players', () => players());
			renderTab(makeServer('online'), '#players');
			const card = await screen.findByRole('article', { name: 'Teleport to coordinates' });
			fireEvent.change(within(card).getByLabelText('X'), { target: { value: '-12.5' } });
			fireEvent.change(within(card).getByLabelText('Z'), { target: { value: '40' } });
			fireEvent.click(within(card).getByRole('button', { name: 'Move' }));
			await waitFor(() => expect(sent()).toContainEqual({ directory: DIR, command: 'tp Alex -12.5 100 40' }));
		});

		it('asks before clearing an inventory', async () => {
			mockInvoke('get_online_players', () => players());
			renderTab(makeServer('online'), '#players');
			fireEvent.click(await screen.findByRole('button', { name: 'Clear inventory' }));
			const dialog = await screen.findByRole('alertdialog');
			expect(within(dialog).getByText("Clear Alex's inventory?")).toBeInTheDocument();
			expect(sent()).not.toContainEqual({ directory: DIR, command: 'clear Alex' });
			fireEvent.click(within(dialog).getByRole('button', { name: 'Clear inventory' }));
			await waitFor(() => expect(sent()).toContainEqual({ directory: DIR, command: 'clear Alex' }));
		});
	});

	describe('Everyone section', () => {
		it('acts on all players, and teleports them to a picked player', async () => {
			mockInvoke('get_online_players', () => twoPlayers());
			renderTab(makeServer('online'), '#everyone');
			fireEvent.click(await screen.findByRole('button', { name: 'Heal everyone' }));
			await waitFor(() =>
				expect(calls('send_server_command')).toContainEqual({
					directory: DIR,
					command: 'effect give @a instant_health 1 10',
				}),
			);

			const card = screen.getByRole('article', { name: 'Teleport everyone to a player' });
			await waitFor(() => expect(within(card).getByRole('combobox')).toHaveTextContent('Alex'));
			fireEvent.click(within(card).getByRole('button', { name: 'Move' }));
			await waitFor(() =>
				expect(calls('send_server_command')).toContainEqual({ directory: DIR, command: 'tp @a[name=!Alex] Alex' }),
			);
		});

		it('disables the actions when no one is online', async () => {
			mockInvoke('get_online_players', () => ({ ...players(), online: 0, players: [] }));
			renderTab(makeServer('online'), '#everyone');
			expect(await screen.findByText('No one is online')).toBeInTheDocument();
			expect(screen.getByRole('button', { name: 'Heal everyone' })).toBeDisabled();
		});
	});

	describe('cards that are the control', () => {
		const rules = () => ({ keep_inventory: { rule: 'keep_inventory', value: false } });
		const sent = () => calls('send_server_command');

		it('switches a game rule from its card and shows it at once', async () => {
			mockInvoke('get_gamerules', rules);
			renderTab(makeServer('online'), '#game-rules');
			const card = await screen.findByRole('article', { name: 'Keep items after dying' });
			const keep = await within(card).findByRole('switch', { name: 'Keep items after dying' });
			expect(keep).toHaveAccessibleDescription('Players keep their experience too.');
			expect(within(card).getByText('Off')).toBeInTheDocument();

			fireEvent.click(keep);
			expect(keep).toBeChecked();
			expect(within(card).getByText('On')).toBeInTheDocument();
			await waitFor(() => expect(sent()).toEqual([{ directory: DIR, command: 'gamerule keep_inventory true' }]));
		});

		it('puts the switch back when the command fails', async () => {
			mockInvoke('get_gamerules', rules);
			mockInvoke('send_server_command', () => {
				throw 'Not running.';
			});
			renderTab(makeServer('online'), '#game-rules');
			const keep = await screen.findByRole('switch', { name: 'Keep items after dying' });
			fireEvent.click(keep);
			await waitFor(() => expect(keep).not.toBeChecked());
		});

		it('ignores clicks while an action is being sent, without disabling the card', async () => {
			let finish = () => {};
			mockInvoke('send_server_command', () => new Promise<void>((resolve) => (finish = resolve)));
			renderTab(makeServer('online'));
			const day = await screen.findByRole('button', { name: 'Day' });
			fireEvent.click(day);
			fireEvent.click(day);
			fireEvent.click(screen.getByRole('button', { name: 'Night' }));
			expect(sent()).toEqual([{ directory: DIR, command: 'time set day' }]);
			expect(day).toBeEnabled();
			expect(day).toHaveAttribute('aria-disabled', 'true');

			finish();
			await waitFor(() => expect(day).not.toHaveAttribute('aria-disabled'));
		});

		it('pins without running the card', async () => {
			renderTab(makeServer('online'));
			const pin = await screen.findByRole('button', { name: 'Unpin Day from the Overview' });
			await waitFor(() => expect(pin).toBeEnabled());
			fireEvent.click(pin);
			await waitFor(() => expect(calls('set_server_toybox')).toHaveLength(1));
			expect(sent()).toEqual([]);
			expect(screen.getByRole('button', { name: 'Day' }).querySelector('button')).toBeNull();
		});

		it('switches operator for the picked player', async () => {
			mockInvoke('get_online_players', () => players());
			renderTab(makeServer('online'), '#players');
			const operator = await screen.findByRole('switch', { name: 'Operator' });
			expect(operator).not.toBeChecked();
			fireEvent.click(operator);
			expect(operator).toBeChecked();
			await waitFor(() => expect(sent()).toEqual([{ directory: DIR, command: 'op Alex' }]));
			// Before the player list is read again, a second click takes it back.
			await waitFor(() => expect(operator).not.toHaveAttribute('aria-disabled'));
			fireEvent.click(operator);
			await waitFor(() => expect(sent()).toContainEqual({ directory: DIR, command: 'deop Alex' }));
		});
	});

	it('shows the one-click cards first, destructive ones last, then the ones with inputs', async () => {
		mockInvoke('get_online_players', () => players());
		renderTab(makeServer('online'), '#players');
		await screen.findByRole('article', { name: 'Heal' });
		const names = screen.getAllByRole('article').map((card) => card.getAttribute('aria-label'));
		expect(names).toEqual([
			'Operator',
			'Add to whitelist',
			'Heal',
			'Feed',
			'Strike with lightning',
			'Launch into the air',
			'Kick',
			'Clear inventory',
			'Ban',
			'Ban IP',
			'Game mode',
			'Teleport to a player',
			'Teleport to coordinates',
			'Give an item',
			'Give experience',
			'Apply an effect',
			'Drop mobs',
		]);
		// The second group is its own grid, so it starts on a new row.
		const grid = (name: string) => screen.getByRole('article', { name }).parentElement;
		expect(grid('Game mode')).not.toBe(grid('Ban IP'));
		expect(grid('Game mode')).toBe(grid('Drop mobs'));
	});

	it('keeps pins off after a failed read, and reads again on the next visit', async () => {
		mockInvoke('get_server_toybox', () => {
			throw 'Could not read .mserve-toybox.json. Access is denied.';
		});
		const first = renderTab(makeServer('offline'));

		expect(await screen.findByRole('alert')).toHaveTextContent('Could not read .mserve-toybox.json');
		const pin = screen.getByRole('button', { name: 'Unpin Day from the Overview' });
		expect(pin).toBeDisabled();
		fireEvent.click(pin);
		expect(calls('set_server_toybox')).toEqual([]);

		first.unmount();
		mockInvoke('get_server_toybox', () => ({ pins: ['time-night'] }));
		renderTab(makeServer('offline'));
		expect(await screen.findByRole('button', { name: 'Pin Day to the Overview' })).toBeEnabled();
		expect(screen.queryByRole('alert')).toBeNull();
	});
});
