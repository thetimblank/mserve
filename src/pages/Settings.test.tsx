import { MemoryRouter, useLocation } from 'react-router-dom';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { toast } from 'sonner';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { ThemeProvider } from '@/components/theme-provider';
import { NetworksProvider } from '@/data/networks';
import { ServersProvider } from '@/data/servers';
import { UserProvider } from '@/data/user';
import Settings from './Settings';

vi.mock('./settings/hooks/use-app-update', () => ({
	useAppUpdate: () => ({ currentVersion: '1.2.3', isVersionReady: true, updateMessage: '', errorMessage: null }),
}));

const CurrentHash = () => <output data-testid='hash'>{useLocation().hash}</output>;

const renderSettings = (hash = '') =>
	render(
		<MemoryRouter initialEntries={[`/settings${hash}`]}>
			<CurrentHash />
			<ThemeProvider defaultTheme='dark'>
				<UserProvider>
					<ServersProvider>
						<NetworksProvider>
							<Settings />
						</NetworksProvider>
					</ServersProvider>
				</UserProvider>
			</ThemeProvider>
		</MemoryRouter>,
	);

const nav = () => screen.getByRole('navigation', { name: 'Settings sections' });

afterEach(() => {
	localStorage.clear();
	vi.restoreAllMocks();
});

describe('Settings Clear all data (BUG-119)', () => {
	const clearAllData = () => {
		const success = vi.spyOn(toast, 'success');
		const error = vi.spyOn(toast, 'error');
		renderSettings('#data');
		fireEvent.click(screen.getByRole('button', { name: 'Clear All Data' }));
		const dialog = screen.getByRole('alertdialog');
		expect(dialog).toHaveTextContent('disconnects playit.gg');
		expect(dialog).toHaveTextContent('statistics');
		fireEvent.click(within(dialog).getByRole('button', { name: 'Clear All Data' }));
		return { success, error };
	};

	const commands = () => invokeMock.mock.calls.map(([command]) => command);

	it('also disconnects playit.gg and deletes the statistics', async () => {
		const { success, error } = clearAllData();

		await waitFor(() => expect(success).toHaveBeenCalled());
		expect(commands()).toContain('disconnect_playit_account');
		expect(commands()).toContain('clear_server_statistics');
		expect(error).not.toHaveBeenCalled();
	});

	it.each([
		['disconnect_playit_account', 'clear_server_statistics', 'the playit.gg account key (in use)'],
		['clear_server_statistics', 'disconnect_playit_account', 'server statistics (in use)'],
	])('says what is left when %s fails, without a success message', async (failing, other, message) => {
		mockInvoke(failing, () => {
			throw 'in use';
		});
		const { success, error } = clearAllData();

		await waitFor(() => expect(error).toHaveBeenCalled());
		expect(error.mock.calls[0][1]?.description).toContain(message);
		expect(commands()).toContain(other);
		expect(success).not.toHaveBeenCalled();
	});
});

describe('Settings legal pages', () => {
	it.each([
		['Privacy Policy', 'What stays on your computer', 'GitHub: updates to mserve'],
		['Terms of Service', 'The Minecraft EULA', null],
	])('opens the %s from the sidebar, with real headings', (title, section, subsection) => {
		renderSettings();
		fireEvent.click(within(nav()).getByRole('button', { name: title }));

		expect(screen.getByRole('heading', { level: 2, name: title })).toBeInTheDocument();
		expect(screen.getByRole('heading', { level: 3, name: section })).toBeInTheDocument();
		if (subsection) expect(screen.getByRole('heading', { level: 4, name: subsection })).toBeInTheDocument();
	});

	it('follows the links between the two documents inside the app', () => {
		renderSettings('#terms');
		fireEvent.click(screen.getAllByRole('link', { name: 'Privacy Policy' })[0]);
		expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent('Privacy Policy');
		expect(screen.getByTestId('hash')).toHaveTextContent('#privacy');

		fireEvent.click(screen.getByRole('link', { name: 'Terms of Service' }));
		expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent('Terms of Service');
	});

	it('opens web links outside the app', () => {
		renderSettings('#privacy');
		const link = screen.getByRole('link', { name: 'Modrinth privacy policy' });
		expect(link).toHaveAttribute('href', 'https://modrinth.com/legal/privacy');
		expect(link).toHaveAttribute('target', '_blank');
	});

	it('lists the third-party licenses and shows a text once opened', async () => {
		renderSettings('#licenses');
		const name = await screen.findByText(/playit-agent-core/);
		expect(screen.queryByText(/Developed Methods LLC/)).not.toBeInTheDocument();
		const details = name.closest('details')!;
		details.open = true;
		fireEvent(details, new Event('toggle'));
		expect(screen.getByText(/Developed Methods LLC/)).toBeInTheDocument();
	});

	it('leads from the error report setting to the privacy policy', () => {
		renderSettings('#data');
		fireEvent.click(screen.getByRole('link', { name: 'Privacy Policy' }));
		expect(screen.getByRole('heading', { level: 2 })).toHaveTextContent('Privacy Policy');
	});
});
