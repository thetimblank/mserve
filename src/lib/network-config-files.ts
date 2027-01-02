/** Reads and writes the files a network is made of. */

import { invoke } from '@tauri-apps/api/core';
import { readManagedConfigFile } from '@/components/server-config-file-editor/file-operations';

interface NetworksConfigContent {
	content: string | null;
}

interface ServerNetworkFileContent {
	relative: string;
	exists: boolean;
	content: string | null;
	/** Read: a staged copy was returned. Write: staged for the next start. */
	staged: boolean;
	/** Write: the file had changed since it was read, and that version was kept as a backup. */
	warning?: string | null;
}

export const readNetworksConfig = (rootPath: string) =>
	invoke<NetworksConfigContent>('read_networks_config', { payload: { rootPath } });

export const writeNetworksConfig = (rootPath: string, content: string) =>
	invoke<NetworksConfigContent>('write_networks_config', { payload: { rootPath, content } });

export const readServerNetworkFile = (directory: string, relative: string) =>
	invoke<ServerNetworkFileContent>('read_server_network_file', { payload: { directory, relative } });

/** `loadedContent` is the text `content` was edited from, empty when there was no file. */
export const writeServerNetworkFile = (
	directory: string,
	relative: string,
	content: string,
	loadedContent: string | null,
) =>
	invoke<ServerNetworkFileContent>('write_server_network_file', {
		payload: { directory, relative, content, loadedContent },
	});

/** OS "file/path not found" (errno 2 on Linux, ERROR_FILE/PATH_NOT_FOUND 2/3 on Windows). */
const isNotFoundError = (error: unknown) => /\(os error [23]\)/.test(String(error));

/**
 * Read a managed config file, returning null when it does not exist yet. Any
 * other failure (permissions, not UTF-8) is rethrown: treating it as "missing"
 * would plan a from-scratch file that replaces the user's whole config.
 */
export const readOptionalManagedFile = async (directory: string, fileName: string): Promise<string | null> => {
	try {
		const result = await readManagedConfigFile(directory, fileName);
		return result.content;
	} catch (error) {
		if (isNotFoundError(error)) return null;
		throw new Error(`Could not read ${fileName} in ${directory}: ${String(error)}`);
	}
};
