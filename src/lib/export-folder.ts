import { invoke } from '@tauri-apps/api/core';

/** What the backend's error starts with when a chosen export folder is gone. */
const EXPORT_FOLDER_MISSING_PREFIX = 'The export folder does not exist';

export const isExportFolderMissingError = (message: string) => message.startsWith(EXPORT_FOLDER_MISSING_PREFIX);

/** The last folder name of `path` ("Downloads" for `C:\Users\you\Downloads\`). A bare root shows as is. */
export const folderDisplayName = (path: string) => {
	const trimmed = path.trim().replace(/[/\\]+$/, '');
	const name = trimmed.slice(Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\')) + 1);
	return name || path.trim();
};

let defaultExportDir: Promise<string> | null = null;

/** The OS Downloads folder, resolved once by the backend. Rejects when it can't be found. */
export const getDefaultExportDir = (): Promise<string> => {
	if (!defaultExportDir) {
		defaultExportDir = invoke<string>('get_default_export_dir')
			.then((path) => path.trim())
			.catch((err) => {
				defaultExportDir = null;
				throw err;
			});
	}
	return defaultExportDir;
};
