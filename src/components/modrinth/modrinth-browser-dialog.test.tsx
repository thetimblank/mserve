import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { openMenu } from '@/test/radix-menu';
import { mockInvoke } from '@/test/tauri-mock';
import ModrinthBrowserDialog from './modrinth-browser-dialog';

const setup = () => {
	mockInvoke('get_modrinth_tags', () => ({ categories: [], gameVersions: [] }));
	mockInvoke('search_modrinth_projects', () => ({ hits: [], offset: 0, limit: 20, totalHits: 0 }));
	const onOpenChange = vi.fn();
	render(
		<ModrinthBrowserDialog
			open
			onOpenChange={onOpenChange}
			title='Browse plugins'
			projectType='plugin'
			pinnedLoaders={['paper']}
			pinnedGameVersion='1.21.4'
			onInstallVersion={vi.fn()}
		/>,
	);
	return onOpenChange;
};

describe('ModrinthBrowserDialog', () => {
	it('closes only the open filter dropdown when the search input is clicked', async () => {
		const onOpenChange = setup();
		const search = await screen.findByRole('searchbox');
		openMenu(screen.getByRole('button', { name: 'Compatibility filter' }));

		// Radix attaches its outside-pointer listener on the next tick.
		await new Promise((resolve) => setTimeout(resolve, 10));
		// While the menu is open it sets `pointer-events: none` on the dialog, so in a real
		// webview the press lands on the body and only the release/click reaches the input.
		fireEvent.pointerDown(document.body);
		fireEvent.mouseDown(document.body);
		await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
		fireEvent.pointerUp(search);
		fireEvent.mouseUp(search);
		fireEvent.click(search);
		await new Promise((resolve) => setTimeout(resolve, 10));

		expect(onOpenChange).not.toHaveBeenCalledWith(false);
		expect(screen.getByRole('dialog')).toBeInTheDocument();
	});

	it('still closes when the overlay is clicked with no dropdown open', async () => {
		const onOpenChange = setup();
		await screen.findByRole('searchbox');
		await new Promise((resolve) => setTimeout(resolve, 10));

		fireEvent.pointerDown(document.body);
		fireEvent.mouseDown(document.body);
		fireEvent.pointerUp(document.body);
		fireEvent.mouseUp(document.body);
		fireEvent.click(document.body);

		await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
	});
});
