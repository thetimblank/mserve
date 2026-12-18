import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { openMenu } from '@/test/radix-menu';
import { mockInvoke } from '@/test/tauri-mock';
import JarDownloadModal from './jar-download-modal';

describe('JarDownloadModal', () => {
	it('closes only the open filter dropdown when the search input is clicked', async () => {
		mockInvoke('list_provider_versions', () => []);
		const onOpenChange = vi.fn();
		render(<JarDownloadModal open onOpenChange={onOpenChange} onDownloaded={vi.fn()} />);
		const search = await screen.findByRole('searchbox');
		openMenu(await screen.findByRole('button', { name: 'Stability filter' }));

		await new Promise((resolve) => setTimeout(resolve, 10));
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
});
