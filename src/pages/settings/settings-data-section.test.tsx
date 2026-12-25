import { afterEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { UserProvider } from '@/data/user';
import { isPublicIpLookupEnabled } from '@/hooks/use-ip-address';
import SettingsDataSection from './settings-data-section';

vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));
vi.mock('@/lib/sentry', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/lib/sentry')>()),
	isReportingAvailable: true,
}));

const STORAGE_KEY = 'mserve.user.v1';

const renderSection = (stored: object = {}) => {
	localStorage.setItem(STORAGE_KEY, JSON.stringify(stored));
	return render(
		<MemoryRouter>
			<UserProvider>
				<SettingsDataSection onClearAllData={() => {}} canClearAllData />
			</UserProvider>
		</MemoryRouter>,
	);
};

const storedExportFolder = () => JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}').export_folder;

afterEach(() => {
	localStorage.clear();
});

describe('SettingsDataSection export folder', () => {
	it('starts empty (Downloads) with Reset disabled', async () => {
		renderSection();
		const input = await screen.findByLabelText('Export folder');
		expect(input).toHaveValue('');
		expect(screen.getByRole('button', { name: 'Reset to Downloads' })).toBeDisabled();
	});

	it('saves a typed folder on blur', async () => {
		renderSection();
		const input = await screen.findByLabelText('Export folder');
		fireEvent.change(input, { target: { value: '  D:\\Exports ' } });
		fireEvent.blur(input);

		await waitFor(() => expect(storedExportFolder()).toBe('D:\\Exports'));
	});

	it('saves the folder picked with Browse', async () => {
		vi.mocked(openDialog).mockResolvedValueOnce('/home/you/worlds');
		renderSection();
		fireEvent.click(await screen.findByRole('button', { name: 'Browse for export folder' }));

		await waitFor(() => expect(storedExportFolder()).toBe('/home/you/worlds'));
		expect(screen.getByLabelText('Export folder')).toHaveValue('/home/you/worlds');
	});

	it('Reset goes back to the Downloads folder', async () => {
		renderSection({ export_folder: '/home/you/worlds' });
		const reset = await screen.findByRole('button', { name: 'Reset to Downloads' });
		await waitFor(() => expect(reset).toBeEnabled());
		fireEvent.click(reset);

		await waitFor(() => expect(storedExportFolder()).toBeNull());
		expect(screen.getByLabelText('Export folder')).toHaveValue('');
	});
});

describe('SettingsDataSection public IP lookup', () => {
	it('is on by default and saves a change at once', async () => {
		renderSection();
		const checkbox = await screen.findByRole('checkbox', { name: 'Look up my public IP address' });
		expect(checkbox).toBeChecked();

		fireEvent.click(checkbox);

		expect(checkbox).not.toBeChecked();
		expect(isPublicIpLookupEnabled()).toBe(false);
	});
});

describe('SettingsDataSection automatic error reports', () => {
	it('is on by default and saves a change at once', async () => {
		renderSection();
		const checkbox = await screen.findByRole('checkbox', { name: 'Send error reports automatically' });
		expect(checkbox).toBeChecked();

		fireEvent.click(checkbox);

		expect(checkbox).not.toBeChecked();
		expect(localStorage.getItem('mserve.errorReports.v1')).toBe('false');
	});

	it('links to the privacy policy', async () => {
		renderSection();
		expect(await screen.findByRole('link', { name: 'Privacy Policy' })).toHaveAttribute('href', '/settings#privacy');
	});
});
