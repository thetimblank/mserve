import { afterEach, describe, expect, it, vi } from 'vitest';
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
	keepInventory: false,
	keepInventoryRule: 'keepInventory',
	banned: [],
	ipBans: [],
});

const renderTab = (server: Server, hash = '') =>
	render(
		<MemoryRouter initialEntries={[`/servers/srv-a/toybox${hash}`]}>
			<ServerToyboxTab server={server} isBusy={false} />
		</MemoryRouter>,
	);

const calls = (name: string) => invokeMock.mock.calls.filter(([command]) => command === name).map(([, args]) => args);

afterEach(() => {
	resetToyboxStore();
	vi.clearAllMocks();
});

describe('ServerToyboxTab', () => {
	it('lists the sections that have landed, in their groups', async () => {
		renderTab(makeServer('online'));
		const nav = screen.getByRole('navigation', { name: 'Settings sections' });
		for (const title of ['World', 'Game rules', 'Players', 'Messages']) {
			expect(within(nav).getByRole('button', { name: title })).toBeInTheDocument();
		}
		for (const title of ['Everyone', 'Timers & schedules', 'Fun', 'Custom buttons']) {
			expect(within(nav).queryByRole('button', { name: title })).toBeNull();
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
});
