import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { Plug } from 'lucide-react';
import { Toaster } from 'sonner';
import { revealItemInDir } from '@tauri-apps/plugin-opener';
import { UserProvider } from '@/data/user';
import { openMenu } from '@/test/radix-menu';
import type { ServerContentItem } from '@/data/servers';
import ServerItemList from './server-item-list';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }));
vi.mock('@tauri-apps/api/webview', () => ({
	getCurrentWebview: () => ({ onDragDropEvent: async () => () => {} }),
}));
vi.mock('@tauri-apps/plugin-dialog', () => ({ open: vi.fn(async () => null) }));
vi.mock('@tauri-apps/plugin-opener', () => ({ openPath: vi.fn(), revealItemInDir: vi.fn() }));

const plugins: ServerContentItem[] = [
	{ name: 'WorldEdit', file: 'worldedit.jar', activated: true, size: 2_000, source: 'modrinth', addedAt: 2 },
	{ name: 'Handmade', file: 'handmade.jar', activated: false, size: 9_000, addedAt: 1 },
];

const renderList = (props: Partial<React.ComponentProps<typeof ServerItemList>> = {}) =>
	render(
		<ServerItemList
			type='plugin'
			icon={<Plug />}
			serverDirectory='C:/servers/test'
			title='Plugins'
			searchPlaceholder='Search plugins'
			emptyLabel='No plugins yet'
			items={plugins}
			{...props}
		/>,
	);

/** Picks `path` in the upload dialog and answers the upload preview with `preview`. */
const pickWorldUpload = (path: string, preview: { names: string[]; replaces: string[] }) => {
	vi.mocked(openDialog).mockResolvedValueOnce(path);
	vi.mocked(invoke).mockImplementation(async (command: string) =>
		command === 'preview_server_item_upload' ? preview : undefined,
	);
	const worldListProps = {
		type: 'world' as const,
		title: 'Worlds',
		items: [{ name: 'world', file: 'world', activated: true, size: 10 }],
	};
	const view = renderList(worldListProps);
	fireEvent.click(screen.getByRole('button', { name: /Drop files/ }));
	/** Re-renders the list as the server page does when the server starts. */
	const lockContent = () =>
		view.rerender(
			<ServerItemList
				icon={<Plug />}
				serverDirectory='C:/servers/test'
				searchPlaceholder='Search worlds'
				emptyLabel='No worlds yet'
				{...worldListProps}
				disabled
			/>,
		);
	return { lockContent };
};

const uploadCalls = () => vi.mocked(invoke).mock.calls.filter(([command]) => command === 'upload_server_item');

const cardTitles = () =>
	screen.queryAllByText(/^(WorldEdit|Handmade)$/).map((element) => element.textContent);

const pickOption = (chipLabel: RegExp, option: string) => {
	const menu = openMenu(screen.getByRole('button', { name: chipLabel }));
	fireEvent.click(within(menu).getByRole('menuitemradio', { name: option }));
};

describe('ServerItemList', () => {
	it('puts a Find on Modrinth card next to the upload card', () => {
		const onFindOnModrinth = vi.fn();
		renderList({ onFindOnModrinth });

		fireEvent.click(screen.getByRole('button', { name: /Find on Modrinth/ }));
		expect(onFindOnModrinth).toHaveBeenCalledTimes(1);
		expect(screen.getByRole('button', { name: /Drop files/ })).toBeInTheDocument();
	});

	it('shows only the upload card and no Source filter for worlds', () => {
		renderList({
			type: 'world',
			title: 'Worlds',
			items: [{ name: 'world', file: 'world', activated: true, size: 10 }],
		});

		expect(screen.queryByRole('button', { name: /Find on Modrinth/ })).not.toBeInTheDocument();
		expect(screen.getByRole('button', { name: /Status filter/ })).toBeInTheDocument();
		expect(screen.queryByRole('button', { name: /Source filter/ })).not.toBeInTheDocument();
	});

	it('lists a world in a subfolder without a way to deactivate it', () => {
		renderList({
			type: 'world',
			title: 'Worlds',
			items: [{ name: 'maps/survival', file: 'maps/survival', activated: true, size: 10 }],
		});

		expect(screen.getByText("In a subfolder, so it can't be deactivated.")).toBeInTheDocument();
		expect(screen.queryByText('Never included in backups')).not.toBeInTheDocument();
		expect(screen.queryByRole('button', { name: /Deactivate/ })).not.toBeInTheDocument();
		expect(screen.getByRole('button', { name: /Export/ })).toBeInTheDocument();
		expect(screen.getByRole('button', { name: /Delete/ })).toBeInTheDocument();
	});

	it('says when backups leave a world out', () => {
		renderList({
			type: 'world',
			title: 'Worlds',
			items: [{ name: 'saves/world', file: 'saves/world', activated: true, size: 10, notBackedUp: true }],
		});

		expect(screen.getByText('Never included in backups')).toBeInTheDocument();
	});

	it('filters by status and source, then clears the filters', () => {
		renderList({ onFindOnModrinth: vi.fn() });
		expect(cardTitles()).toEqual(['Handmade', 'WorldEdit']);

		pickOption(/Status filter/, 'Inactive');
		expect(cardTitles()).toEqual(['Handmade']);

		pickOption(/Source filter/, 'Modrinth');
		expect(cardTitles()).toEqual([]);
		expect(screen.getByText('No plugins match these filters.')).toBeInTheDocument();

		fireEvent.click(screen.getByRole('button', { name: 'Clear filters' }));
		expect(cardTitles()).toEqual(['Handmade', 'WorldEdit']);
	});

	it('sorts by recently added', () => {
		renderList();
		pickOption(/Sort by/, 'Recently added');
		expect(cardTitles()).toEqual(['WorldEdit', 'Handmade']);
	});

	it('offers Modrinth from the empty state and hides the filter bar', () => {
		const onFindOnModrinth = vi.fn();
		renderList({ items: [], onFindOnModrinth });

		expect(screen.queryByRole('searchbox')).not.toBeInTheDocument();
		const empty = screen.getByText('No plugins yet').closest('[data-slot="empty-state"]') as HTMLElement;
		fireEvent.click(within(empty).getByRole('button', { name: 'Find on Modrinth' }));
		expect(onFindOnModrinth).toHaveBeenCalledTimes(1);
	});

	it('opens a datapack at the path the scan reported, which follows level-name', async () => {
		renderList({
			type: 'datapack',
			title: 'Datapacks',
			items: [
				{ name: 'Tweaks', file: 'tweaks.zip', activated: true, path: 'C:/servers/test/survival/datapacks/tweaks.zip' },
			],
		});

		fireEvent.click(screen.getByRole('button', { name: 'Open Folder' }));
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('open_server_path', {
				path: 'C:/servers/test/survival/datapacks/tweaks.zip',
			}),
		);
	});

	it('opens a world at the path the scan reported, which follows the world container (BUG-047)', async () => {
		renderList({
			type: 'world',
			title: 'Worlds',
			items: [{ name: 'survival', file: 'survival', activated: true, path: 'C:/servers/test/worlds/survival' }],
		});

		fireEvent.click(screen.getByRole('button', { name: 'Open Folder' }));
		await waitFor(() =>
			expect(invoke).toHaveBeenCalledWith('open_server_path', { path: 'C:/servers/test/worlds/survival' }),
		);
	});

	describe('world export', () => {
		const worldProps = {
			type: 'world' as const,
			title: 'Worlds',
			items: [{ name: 'survival', file: 'survival', activated: true, size: 10 }],
		};

		const renderWorlds = (stored: object, props: Partial<React.ComponentProps<typeof ServerItemList>> = {}) => {
			localStorage.setItem('mserve.user.v1', JSON.stringify(stored));
			return render(
				<UserProvider>
					<Toaster />
					<ServerItemList
						icon={<Plug />}
						serverDirectory='C:/servers/test'
						searchPlaceholder='Search worlds'
						emptyLabel='No worlds yet'
						{...worldProps}
						{...props}
					/>
				</UserProvider>,
			);
		};

		beforeEach(() => {
			vi.mocked(invoke).mockReset();
		});

		afterEach(() => {
			localStorage.clear();
		});

		it('names the chosen folder on the button and exports there', async () => {
			vi.mocked(invoke).mockResolvedValue({ path: 'D:\\Backups\\survival.zip' });
			renderWorlds({ export_folder: 'D:\\Backups\\' });

			fireEvent.click(await screen.findByRole('button', { name: 'Export to Backups' }));

			await waitFor(() =>
				expect(invoke).toHaveBeenCalledWith('export_server_world', {
					payload: { directory: 'C:/servers/test', itemType: 'world', file: 'survival' },
					exportDir: 'D:\\Backups\\',
				}),
			);
			expect(await screen.findByText('survival has been exported to D:\\Backups\\survival.zip')).toBeInTheDocument();
			fireEvent.click(screen.getByRole('button', { name: 'Show in folder' }));
			expect(revealItemInDir).toHaveBeenCalledWith('D:\\Backups\\survival.zip');
		});

		it('says Downloads and sends no folder before one is chosen', async () => {
			vi.mocked(invoke).mockResolvedValue({ path: 'C:/Users/you/Downloads/survival.zip' });
			renderWorlds({});

			fireEvent.click(await screen.findByRole('button', { name: 'Export to Downloads' }));

			await waitFor(() =>
				expect(invoke).toHaveBeenCalledWith('export_server_world', {
					payload: { directory: 'C:/servers/test', itemType: 'world', file: 'survival' },
					exportDir: null,
				}),
			);
		});

		it('links a missing custom folder to the setting', async () => {
			const onOpenExportSettings = vi.fn();
			vi.mocked(invoke).mockRejectedValue(
				'The export folder does not exist: D:\\gone. Choose another one in Settings.',
			);
			renderWorlds({ export_folder: 'D:\\gone' }, { onOpenExportSettings });

			fireEvent.click(await screen.findByRole('button', { name: 'Export to gone' }));

			expect(await screen.findByText(/The export folder does not exist/)).toBeInTheDocument();
			fireEvent.click(screen.getByRole('button', { name: 'Open settings' }));
			expect(onOpenExportSettings).toHaveBeenCalledTimes(1);
		});
	});

	describe('world upload', () => {
		beforeEach(() => {
			vi.mocked(invoke).mockReset();
		});

		const splitPreview = {
			names: ['world', 'world_nether', 'world_the_end'],
			replaces: ['world'],
		};

		it('asks before a split world zip replaces the live world, and Cancel installs nothing', async () => {
			pickWorldUpload(String.raw`C:\maps\CoolMap.zip`, splitPreview);

			const dialog = await screen.findByRole('alertdialog');
			expect(within(dialog).getByText('Replace "world"?')).toBeInTheDocument();
			expect(dialog).toHaveTextContent(
				'"CoolMap.zip" holds the world folders "world", "world_nether" and "world_the_end", which are installed under those names. The existing world "world" will be moved to the recycling bin.',
			);
			expect(dialog.textContent).not.toContain(String.fromCharCode(0x2014));

			fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
			await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
			await waitFor(() => expect(screen.getByRole('button', { name: /Drop files/ })).toBeEnabled());
			expect(uploadCalls()).toEqual([]);
		});

		it('uploads once the replacement is confirmed', async () => {
			pickWorldUpload('C:/maps/survival', { names: ['survival'], replaces: ['survival'] });

			const dialog = await screen.findByRole('alertdialog');
			expect(dialog).toHaveTextContent('"survival" is installed as "survival".');
			fireEvent.click(within(dialog).getByRole('button', { name: 'Replace' }));

			await waitFor(() =>
				expect(uploadCalls()).toEqual([
					[
						'upload_server_item',
						{ payload: { directory: 'C:/servers/test', itemType: 'world', sourcePath: 'C:/maps/survival' } },
					],
				]),
			);
		});

		it('drops the question and replaces nothing when the server starts meanwhile', async () => {
			const { lockContent } = pickWorldUpload('C:/maps/CoolMap.zip', splitPreview);
			await screen.findByRole('alertdialog');

			lockContent();

			await waitFor(() => expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument());
			expect(uploadCalls()).toEqual([]);
		});

		it('uploads without asking when nothing would be replaced', async () => {
			pickWorldUpload('C:/maps/Fresh.zip', { names: ['Fresh'], replaces: [] });

			await waitFor(() => expect(uploadCalls()).toHaveLength(1));
			expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
		});
	});
});
