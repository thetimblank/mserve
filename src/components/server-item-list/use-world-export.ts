import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { revealItemInDir } from '@tauri-apps/plugin-opener';
import { toast } from 'sonner';
import { useExportFolderSetting } from '@/data/user';
import { folderDisplayName, getDefaultExportDir, isExportFolderMissingError } from '@/lib/export-folder';
import { getErrorMessage } from '@/lib/utils';
import type { Item } from './types';

/**
 * Exporting a world to the user's export folder. `folderName` labels the
 * button ("Export to Downloads"); `exportWorld` runs it and reports through toasts.
 */
export const useWorldExport = (serverDirectory: string, onOpenExportSettings?: () => void) => {
	const exportFolder = useExportFolderSetting();
	const [defaultFolder, setDefaultFolder] = React.useState<string | null>(null);

	React.useEffect(() => {
		if (exportFolder) return;
		let active = true;
		getDefaultExportDir()
			.then((path) => active && setDefaultFolder(path))
			.catch(() => active && setDefaultFolder(null));
		return () => {
			active = false;
		};
	}, [exportFolder]);

	const resolvedFolder = exportFolder ?? defaultFolder;
	const folderName = resolvedFolder ? folderDisplayName(resolvedFolder) : 'Downloads';

	const exportWorld = async (item: Item) => {
		const toastId = toast.loading(`Exporting ${item.file}...`);
		try {
			const result = await invoke<{ path: string }>('export_server_world', {
				payload: { directory: serverDirectory, itemType: 'world', file: item.file },
				exportDir: exportFolder,
			});
			toast.success(`${item.file} has been exported to ${result.path}`, {
				id: toastId,
				action: {
					label: 'Show in folder',
					onClick: async () => {
						try {
							await revealItemInDir(result.path);
						} catch (err) {
							toast.error(getErrorMessage(err, 'Could not open the folder.'));
						}
					},
				},
			});
			return true;
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to export item.');
			toast.error(message, {
				id: toastId,
				action:
					onOpenExportSettings && isExportFolderMissingError(message)
						? { label: 'Open settings', onClick: onOpenExportSettings }
						: undefined,
			});
			return false;
		}
	};

	return { folderName, exportWorld };
};
