import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { Toaster } from 'sonner';

import { mockInvoke } from '@/test/tauri-mock';

import { ServerIconTile } from './server-icon-tile';

vi.mock('@tauri-apps/api/webview', () => ({
	getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));

const pickedPath = vi.hoisted(() => ({ value: null as string | null }));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => pickedPath.value) }));

const setIcon = vi.hoisted(() => vi.fn());
vi.mock('@/lib/server-icon', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/lib/server-icon')>()),
	setServerIconFromPath: setIcon,
}));

const DIRECTORY = 'C:/servers/Survival';

beforeEach(() => {
	pickedPath.value = null;
	setIcon.mockReset();
	setIcon.mockResolvedValue(undefined);
});

const renderTile = (props: Partial<React.ComponentProps<typeof ServerIconTile>> = {}) =>
	render(
		<>
			<ServerIconTile directory={DIRECTORY} {...props} />
			<Toaster />
		</>,
	);

describe('ServerIconTile', () => {
	it('shows the server icon from disk, or a placeholder without one', async () => {
		mockInvoke('get_server_icon', () => 'data:image/png;base64,AAAA');
		const { unmount } = renderTile();
		await waitFor(() =>
			expect(screen.getByRole('button', { name: 'Change server icon' }).querySelector('img')).toHaveAttribute(
				'src',
				'data:image/png;base64,AAAA',
			),
		);
		unmount();

		mockInvoke('get_server_icon', () => null);
		renderTile();
		expect(await screen.findByRole('button', { name: 'Add a server icon' })).toBeInTheDocument();
	});

	it('saves a picked image, reloads the tile, toasts and reports the change', async () => {
		let stored: string | null = null;
		mockInvoke('get_server_icon', () => stored);
		setIcon.mockImplementation(async () => {
			stored = 'data:image/png;base64,BBBB';
		});
		pickedPath.value = 'C:/pictures/logo.png';
		const onChanged = vi.fn();
		renderTile({ onChanged });

		fireEvent.click(await screen.findByRole('button', { name: 'Add a server icon' }));

		await waitFor(() => expect(setIcon).toHaveBeenCalledWith(DIRECTORY, 'C:/pictures/logo.png'));
		await waitFor(() =>
			expect(screen.getByRole('button', { name: 'Change server icon' }).querySelector('img')).toHaveAttribute(
				'src',
				'data:image/png;base64,BBBB',
			),
		);
		expect(onChanged).toHaveBeenCalledTimes(1);
		expect(await screen.findByText(/Server icon saved/)).toBeInTheDocument();
	});

	it('uses the caller\'s messages and toasts an error when the image cannot be used', async () => {
		mockInvoke('get_server_icon', () => null);
		setIcon.mockRejectedValue(new Error('This image could not be read.'));
		pickedPath.value = 'C:/pictures/broken.png';
		const onChanged = vi.fn();
		renderTile({ onChanged, errorMessage: 'Could not use that image.' });

		fireEvent.click(await screen.findByRole('button', { name: 'Add a server icon' }));

		expect(await screen.findByText('This image could not be read.')).toBeInTheDocument();
		expect(onChanged).not.toHaveBeenCalled();
	});

	it('is inert while disabled', async () => {
		mockInvoke('get_server_icon', () => null);
		renderTile({ disabled: true });
		expect(await screen.findByRole('button', { name: 'Add a server icon' })).toBeDisabled();
	});
});
