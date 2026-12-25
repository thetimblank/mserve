import { afterEach, describe, expect, it, vi } from 'vitest';
import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { emitTauriEvent, invokeMock, listenMock, mockInvoke } from '@/test/tauri-mock';
import { CloseWarningDialog } from './close-warning-dialog';

const user = vi.hoisted(() => ({ suppress_close_warning: false }));

vi.mock('@/data/user', () => ({ useUser: () => ({ user }) }));
vi.mock('@/data/servers', () => ({
	useServers: () => ({
		servers: [
			{ name: 'Survival', directory: 'C:\\servers\\survival' },
			{ name: 'Creative', directory: 'C:\\servers\\creative' },
		],
	}),
}));

const invoked = () => invokeMock.mock.calls.map(([command]) => command);

const show = async () => {
	render(<CloseWarningDialog />);
	await waitFor(() => expect(listenMock).toHaveBeenCalledTimes(3));
	// The listeners register once their `listen` promises resolve.
	await act(async () => {});
};

const requestClose = (runningServerDirectories: string[]) =>
	act(() => emitTauriEvent('app-close-requested', { runningServerDirectories }));

afterEach(() => {
	user.suppress_close_warning = false;
	vi.useRealTimers();
});

describe('CloseWarningDialog', () => {
	it('closes without asking when no server is running', async () => {
		await show();
		requestClose([]);
		expect(invoked()).toEqual(['confirm_close']);
		expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
	});

	it('stops the servers instead of killing them when the warning is off', async () => {
		user.suppress_close_warning = true;
		await show();
		requestClose(['C:\\servers\\survival']);
		expect(invoked()).toEqual(['confirm_close']);
		// Waiting shows without any event from the backend.
		expect(screen.getByRole('alertdialog')).toHaveTextContent('SurvivalSaving and stopping');
	});

	it('still offers to force the quit when the backend refuses to close', async () => {
		mockInvoke('confirm_close', () => {
			throw 'nope';
		});
		await show();
		vi.useFakeTimers();
		await act(async () => emitTauriEvent('app-close-requested', { runningServerDirectories: [] }));
		act(() => vi.advanceTimersByTime(1500));
		fireEvent.click(screen.getByRole('button', { name: 'Force quit now' }));
		expect(invoked()).toEqual(['confirm_close', 'force_quit']);
	});

	it('can be cancelled before anything is stopped', async () => {
		await show();
		requestClose(['C:\\servers\\survival']);
		expect(screen.getByRole('alertdialog')).toHaveTextContent('so the world and player data are saved');

		fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

		expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
		expect(invoked()).toEqual([]);
	});

	it('shows what it waits for, with no way back but to force the quit', async () => {
		await show();
		vi.useFakeTimers();
		requestClose(['C:\\servers\\survival', 'C:\\servers\\creative']);
		fireEvent.click(screen.getByRole('button', { name: 'Stop All & Shut Down' }));
		expect(invoked()).toEqual(['confirm_close']);

		act(() =>
			emitTauriEvent('app-quit-progress', {
				stopping: ['C:\\servers\\survival'],
				// Backup slots are named by the backend's normalized key.
				finishing: ['c:/servers/creative'],
			}),
		);
		const dialog = screen.getByRole('alertdialog');
		expect(dialog).toHaveTextContent('SurvivalSaving and stopping');
		expect(dialog).toHaveTextContent('CreativeFinishing a backup or restore');
		expect(dialog).toHaveTextContent('Forcing it loses unsaved progress and can leave a restore half done.');
		expect(screen.queryByRole('button', { name: 'Cancel' })).not.toBeInTheDocument();
		fireEvent.keyDown(dialog, { key: 'Escape' });
		expect(screen.getByRole('alertdialog')).toBeInTheDocument();

		const force = screen.getByRole('button', { name: 'Force quit now' });
		expect(force).toBeDisabled();
		act(() => vi.advanceTimersByTime(1500));
		fireEvent.click(force);
		expect(invoked()).toEqual(['confirm_close', 'force_quit']);
	});

	it('waits for the servers before an update, and goes away if the install fails', async () => {
		await show();
		vi.useFakeTimers();
		act(() =>
			emitTauriEvent('app-quit-progress', {
				forUpdate: true,
				stopping: ['C:\\servers\\survival'],
				finishing: [],
			}),
		);
		const dialog = screen.getByRole('alertdialog');
		expect(dialog).toHaveTextContent('Installing the update');
		act(() => vi.advanceTimersByTime(1500));
		fireEvent.click(screen.getByRole('button', { name: 'Force stop now' }));
		expect(invoked()).toEqual(['force_quit']);

		act(() => emitTauriEvent('app-quit-progress', { forUpdate: true, stopping: [], finishing: [] }));
		expect(dialog).toHaveTextContent('Your servers have stopped.');
		expect(screen.queryByRole('button')).not.toBeInTheDocument();

		act(() => emitTauriEvent('app-quit-cancelled', null));
		expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
	});

	it('opens in a window reopened while the app is closing', async () => {
		await show();
		act(() => emitTauriEvent('app-quit-progress', { stopping: ['D:/elsewhere/lobby'], finishing: [] }));
		expect(screen.getByRole('alertdialog')).toHaveTextContent('lobbySaving and stopping');
	});
});
