import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import type { Server } from '@/data/servers';
import type { ServerToyboxSchedules, ToyboxCountdown, ToyboxTimer } from '@/lib/toybox/schedules';
import { resetToyboxStore } from '@/lib/toybox/toybox-store';
import { emitTauriEvent, invokeMock, mockInvoke } from '@/test/tauri-mock';
import ServerToyboxTab from './server-toybox-tab';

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

const renderTab = (server: Server, hash: string) =>
	render(
		<MemoryRouter initialEntries={[`/servers/srv-a/toybox${hash}`]}>
			<ServerToyboxTab server={server} isBusy={false} />
		</MemoryRouter>,
	);

const calls = (name: string) => invokeMock.mock.calls.filter(([command]) => command === name).map(([, args]) => args);

const timer: ToyboxTimer = {
	id: 't1',
	name: 'Build contest',
	seconds: 600,
	display: 'bossbar',
	color: 'gold',
	end: { type: 'message', message: { text: 'Time is up!', color: 'gold', display: 'title' } },
};

const stored = (over: Partial<ServerToyboxSchedules> = {}): ServerToyboxSchedules => ({
	announcements: [],
	timers: [],
	schedules: [],
	unsupported: 0,
	...over,
});

const countdown = (remainingSeconds: number): ToyboxCountdown => ({
	id: 'countdown-1',
	name: 'Build contest',
	timerId: 't1',
	display: 'bossbar',
	color: 'gold',
	totalSeconds: 600,
	remainingSeconds,
	endsAt: Date.now() + remainingSeconds * 1000,
});

beforeEach(() => {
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

describe('Toybox announcements', () => {
	it('adds and edits an announcement while the server is offline, saving as it changes', async () => {
		mockInvoke('get_server_toybox_schedules', () => stored());
		mockInvoke('set_server_toybox_schedules', () => stored());
		renderTab(makeServer('offline'), '#messages');

		fireEvent.click(await screen.findByRole('button', { name: 'Add announcement' }));
		await waitFor(() => expect(calls('set_server_toybox_schedules')).toHaveLength(1));
		const [first] = calls('set_server_toybox_schedules') as { patch: { announcements: unknown[] } }[];
		expect(first.patch).toEqual({
			announcements: [
				expect.objectContaining({
					enabled: true,
					everyMinutes: 30,
					onlyWhenPlayersOnline: true,
					message: { text: '', color: 'gold', display: 'chat' },
				}),
			],
		});

		const card = screen.getByRole('article', { name: 'Announcement 1' });
		const text = within(card).getByLabelText('Message');
		text.focus();
		fireEvent.change(text, { target: { value: 'Vote for us!' } });
		fireEvent.blur(text);
		await waitFor(() => expect(calls('set_server_toybox_schedules')).toHaveLength(2));
		expect(calls('set_server_toybox_schedules')[1]).toMatchObject({
			directory: DIR,
			patch: { announcements: [{ message: { text: 'Vote for us!' } }] },
		});
	});

	it('does not save a repeat that is out of range', async () => {
		mockInvoke('get_server_toybox_schedules', () =>
			stored({
				announcements: [
					{
						id: 'a1',
						enabled: true,
						message: { text: 'Hi', color: 'gold', display: 'chat' },
						everyMinutes: 30,
						onlyWhenPlayersOnline: false,
					},
				],
			}),
		);
		renderTab(makeServer('offline'), '#messages');
		const every = await screen.findByLabelText('Every');
		every.focus();
		fireEvent.change(every, { target: { value: '0' } });
		fireEvent.blur(every);
		expect(every).toHaveAttribute('aria-invalid', 'true');
		expect(screen.getByText('A whole number from 1 to 10080.')).toBeInTheDocument();
		await act(() => new Promise((resolve) => setTimeout(resolve, 50)));
		expect(calls('set_server_toybox_schedules')).toEqual([]);
	});

	it('offers colored messages, titles and the action bar next to Broadcast', async () => {
		renderTab(makeServer('online'), '#messages');
		for (const name of ['Broadcast', 'Message in color', 'Title', 'Action bar']) {
			expect(await screen.findByRole('article', { name })).toBeInTheDocument();
		}
		const title = screen.getByRole('article', { name: 'Title' });
		fireEvent.change(within(title).getByLabelText('Title'), { target: { value: 'Welcome' } });
		fireEvent.click(within(title).getByRole('button', { name: 'Show title' }));
		await waitFor(() =>
			expect(calls('send_server_command')).toEqual([
				{ directory: DIR, command: 'title @a subtitle {"text":""}' },
				{ directory: DIR, command: 'title @a title {"text":"Welcome","color":"white"}' },
			]),
		);
	});
});

describe('Toybox timers & schedules', () => {
	it('keeps the editors open offline but countdowns off', async () => {
		mockInvoke('get_server_toybox_schedules', () =>
			stored({
				timers: [timer],
				schedules: [
					{ id: 's1', enabled: true, when: { type: 'daily', time: '04:00' }, action: { type: 'backup' } },
				],
			}),
		);
		renderTab(makeServer('offline'), '#timers');

		expect(await screen.findByText('Countdowns run while the server is online.')).toBeInTheDocument();
		expect(screen.getByRole('button', { name: 'Start Build contest' })).toBeDisabled();
		expect(screen.getByLabelText('Time')).toHaveValue('04:00');
		expect(calls('get_toybox_countdowns')).toEqual([]);

		fireEvent.click(screen.getByRole('button', { name: 'Add schedule' }));
		await waitFor(() => expect(calls('set_server_toybox_schedules')).toHaveLength(1));
		expect(calls('set_server_toybox_schedules')[0]).toMatchObject({
			patch: {
				timers: [timer],
				schedules: [
					{ id: 's1' },
					{ enabled: true, when: { type: 'daily', time: '04:00' }, action: { type: 'restart', warningMinutes: 5 } },
				],
			},
		});
	});

	it('starts a saved timer, shows it running and follows toybox-timer-state', async () => {
		mockInvoke('get_server_toybox_schedules', () => stored({ timers: [timer] }));
		mockInvoke('get_toybox_countdowns', () => []);
		mockInvoke('start_toybox_timer', () => [countdown(600)]);
		mockInvoke('cancel_toybox_countdown', () => []);
		renderTab(makeServer('online'), '#timers');

		expect(await screen.findByText('No countdown is running.')).toBeInTheDocument();
		fireEvent.click(screen.getByRole('button', { name: 'Start Build contest' }));
		await waitFor(() => expect(calls('start_toybox_timer')).toEqual([{ directory: DIR, timer }]));
		expect(await screen.findByLabelText('Build contest time left')).toHaveTextContent('10:00');

		act(() => emitTauriEvent('toybox-timer-state', { directory: DIR, countdowns: [countdown(65)] }));
		expect(screen.getByLabelText('Build contest time left')).toHaveTextContent('1:05');

		fireEvent.click(screen.getByRole('button', { name: 'Cancel Build contest' }));
		await waitFor(() => expect(calls('cancel_toybox_countdown')).toEqual([{ directory: DIR, id: 'countdown-1' }]));
		expect(await screen.findByText('No countdown is running.')).toBeInTheDocument();

		// Another server's countdowns are not shown here.
		act(() => emitTauriEvent('toybox-timer-state', { directory: 'C:/servers/b', countdowns: [countdown(30)] }));
		expect(screen.queryByLabelText('Build contest time left')).toBeNull();
	});

	it('notes the boss bar fallback on old versions', async () => {
		mockInvoke('get_server_toybox_schedules', () => stored({ timers: [timer] }));
		renderTab(makeServer('offline', '1.12.2'), '#timers');
		expect(
			await screen.findByText('Boss bars need Minecraft 1.13 or newer, so it shows in the action bar here.'),
		).toBeInTheDocument();
	});

	it('says why the editors could not load', async () => {
		mockInvoke('get_server_toybox_schedules', () => {
			throw 'Could not read .mserve-toybox.json. Access is denied.';
		});
		renderTab(makeServer('offline'), '#timers');
		expect(await screen.findByText('Could not read .mserve-toybox.json. Access is denied.')).toBeInTheDocument();
	});
});
