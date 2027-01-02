/**
 * Server folders in memory behind the mocked `invoke`, for the network code:
 * config files, the port mserve checks and what is staged. A folder in
 * `running` stages writes, as the backend does while its JVM runs.
 */
import { mockInvoke } from './tauri-mock';

type Payload = { directory: string; fileName?: string; relative?: string; content?: string; loadedContent?: string | null };

export const createFakeServerFiles = () => {
	const files = new Map<string, string>();
	const pending = new Map<string, string>();
	const ports = new Map<string, number>();
	const pendingPorts = new Map<string, number>();
	const running = new Set<string>();
	/** `directory/file` paths whose writes fail. */
	const broken = new Set<string>();
	/** `directory/file` paths whose writes succeed with this warning. */
	const warnings = new Map<string, string>();
	/** The text each written path was said to be edited from. */
	const loaded = new Map<string, string | null>();
	/** The paths written or staged, in order. */
	const writes: string[] = [];

	const read = (path: string) => pending.get(path) ?? files.get(path);

	const write = (directory: string, name: string, content: string, loadedContent: string | null = null) => {
		const path = `${directory}/${name}`;
		if (broken.has(path)) throw `Failed to write ${name}: access denied`;
		writes.push(path);
		loaded.set(path, loadedContent);
		const staged = running.has(directory);
		(staged ? pending : files).set(path, content);
		return { content, staged, warning: warnings.get(path) ?? null };
	};

	const install = () => {
		mockInvoke('read_managed_server_config_file', (args) => {
			const { directory, fileName } = args?.payload as Payload;
			const content = read(`${directory}/${fileName}`);
			if (content === undefined) throw 'The system cannot find the file specified. (os error 2)';
			return { content };
		});
		mockInvoke('write_managed_server_config_file', (args) => {
			const { directory, fileName, content, loadedContent } = args?.payload as Payload;
			return write(directory, fileName as string, content as string, loadedContent);
		});
		mockInvoke('read_server_network_file', (args) => {
			const { directory, relative } = args?.payload as Payload;
			return { content: read(`${directory}/${relative}`) ?? null, staged: false };
		});
		mockInvoke('write_server_network_file', (args) => {
			const { directory, relative, content, loadedContent } = args?.payload as Payload;
			return write(directory, relative as string, content as string, loadedContent);
		});
		mockInvoke('get_server_network_port', (args) => {
			const directory = args?.directory as string;
			return pendingPorts.get(directory) ?? ports.get(directory) ?? null;
		});
		mockInvoke('set_server_network_port', (args) => {
			const directory = args?.directory as string;
			writes.push(`${directory}/mserve.json`);
			(running.has(directory) ? pendingPorts : ports).set(directory, args?.port as number);
			return { staged: running.has(directory) };
		});
		mockInvoke('get_pending_settings', (args) => {
			const prefix = `${args?.directory as string}/`;
			const staged = [...pending.keys()].filter((path) => path.startsWith(prefix));
			return {
				count: staged.length,
				files: Object.fromEntries(
					staged.map((path) => [path.slice(prefix.length), { kind: 'text', content: '', baseHash: '' }]),
				),
			};
		});
	};

	return { files, pending, ports, running, broken, warnings, loaded, writes, read, install };
};
