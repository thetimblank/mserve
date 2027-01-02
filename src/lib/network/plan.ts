/**
 * Turns a network record into the config changes that make the servers match it,
 * and writes them. Every file is read as it will be on the server's next start
 * (with what is staged), and only files with a changed value are written, so
 * planning twice in a row gives nothing the second time. While a server runs the
 * backend stages its changes instead of writing them.
 */
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';

import { writeManagedConfigFile } from '@/components/server-config-file-editor/file-operations';
import { parsePropertiesMap } from '@/components/server-config-file-editor/properties-config';
import type { Server } from '@/data/servers';
import {
	readOptionalManagedFile,
	readServerNetworkFile,
	writeServerNetworkFile,
} from '@/lib/network-config-files';
import {
	FORWARDING_SECRET_FILE,
	PAPER_GLOBAL_CONFIG_RELATIVE,
	uniqueNetworkAlias,
	type ManagedNetwork,
	type NetworkMember,
	type RemovedMember,
} from '@/lib/network-schema';
import { getErrorMessage } from '@/lib/utils';
import {
	buildCheckedPortEdit,
	CHECKED_PORT_TARGET,
	getBackendSoftware,
	planBackendJoin,
	planBackendRestore,
	SPIGOT_CONFIG_FILE,
	PAPER_LEGACY_CONFIG_FILE,
	type BackendFiles,
	type FileEdit,
} from './backend-config';
import {
	buildProxyConfig,
	isPlaceholderEntry,
	PROXY_CONFIG_FILES,
	readProxyConfig,
	resolveProxyKind,
	type ProxyConfig,
	type ProxyKind,
} from './proxy-config';

export type NetworkFileChange = FileEdit & {
	serverId: string;
	serverName: string;
	directory: string;
	/** The file as it is named in the UI. */
	label: string;
	role: 'proxy' | 'backend' | 'removed';
};

export type NetworkPlanProblem = { serverId: string; serverName: string; message: string };

export type NetworkPlan = {
	changes: NetworkFileChange[];
	/** Servers whose files couldn't be read or understood: nothing is planned for them. */
	problems: NetworkPlanProblem[];
	/** Each member's name in the proxy config. */
	aliases: Map<string, string>;
	proxyKind: ProxyKind | null;
	/** The proxy's config as it is now, when it could be read. */
	proxyConfig: ProxyConfig | null;
};

export const fetchCheckedPort = async (directory: string): Promise<number | null> =>
	(await invoke<number | null>('get_server_network_port', { directory })) ?? null;

/** Reads the files of a backend; the ones its software never uses are left out. */
export const readBackendFiles = async (server: Server): Promise<BackendFiles> => {
	const software = getBackendSoftware(server);
	const network = async (relative: string) =>
		(await readServerNetworkFile(server.directory, relative)).content ?? null;
	const [properties, spigot, paperGlobal, paper, checkedPort] = await Promise.all([
		readOptionalManagedFile(server.directory, 'server.properties'),
		software === 'other' ? null : readOptionalManagedFile(server.directory, SPIGOT_CONFIG_FILE),
		software === 'paper' ? network(PAPER_GLOBAL_CONFIG_RELATIVE) : null,
		software === 'paper' ? network(PAPER_LEGACY_CONFIG_FILE) : null,
		fetchCheckedPort(server.directory),
	]);
	return { properties, spigot, paperGlobal, paper, checkedPort };
};

/** The port and address the server has now, for matching and restoring. */
export const readBackendAddress = (files: BackendFiles, server: Server) => {
	const values = files.properties === null ? new Map<string, string>() : parsePropertiesMap(files.properties);
	const port = Number(values.get('server-port'));
	return {
		port: Number.isInteger(port) && port > 0 && port <= 65535 ? port : (files.checkedPort ?? server.telemetry_port ?? null),
		serverIp: values.get('server-ip') ?? '',
	};
};

/** Ports that other servers and networks use, leaving out `serverId`'s own. */
export const collectTakenPorts = (
	networks: ManagedNetwork[],
	servers: Server[],
	serverId: string,
): Set<number> => {
	const taken = new Set<number>();
	const behind = new Map<string, number>();
	for (const network of networks) {
		if (servers.some((server) => server.id === network.proxyServerId)) taken.add(network.basePort);
		for (const member of network.members) behind.set(member.serverId, member.port);
		// A server that left mserve still has its proxy entry, and may be running.
		for (const entry of network.remembered ?? []) if (entry.serverId !== serverId) taken.add(entry.port);
	}
	for (const server of servers) {
		if (server.id === serverId) continue;
		const port = behind.get(server.id) ?? server.telemetry_port;
		if (port) taken.add(port);
	}
	return taken;
};

const addressOf = (entry: { host: string; port: number }) => `${entry.host}:${entry.port}`;

/** Names in the proxy config for members and removed backends, stored or found by address. */
const resolveAliases = (
	network: ManagedNetwork,
	servers: Server[],
	kind: ProxyKind | null,
	config: ProxyConfig | null,
) => {
	const entries = config?.servers ?? [];
	const byId = new Map(servers.map((server) => [server.id, server]));
	// BungeeCord matches names without case, and new aliases are lower case.
	const taken = new Set(
		[
			...entries.filter((entry) => !kind || !isPlaceholderEntry(kind, entry)).map((entry) => entry.name),
			...network.members.flatMap((member) => (member.alias ? [member.alias] : [])),
		].map((name) => name.toLowerCase()),
	);
	const byAddress = (entry: { host: string; port: number }) =>
		entries.find((candidate) => candidate.address === addressOf(entry))?.name;

	const aliases = new Map<string, string>();
	for (const member of network.members) {
		let alias = member.alias ?? byAddress(member);
		if (!alias) {
			alias = uniqueNetworkAlias(byId.get(member.serverId)?.name ?? member.serverId, taken);
		}
		taken.add(alias);
		aliases.set(member.serverId, alias);
	}
	const removed = (network.removed ?? []).flatMap((entry) => entry.alias ?? byAddress(entry) ?? []);
	return { aliases, removed };
};

type PlanOptions = {
	/** Only drop and restore the backends that left, leaving every other difference. */
	removalsOnly?: boolean;
};

export const planNetwork = async (
	network: ManagedNetwork,
	networks: ManagedNetwork[],
	servers: Server[],
	{ removalsOnly = false }: PlanOptions = {},
): Promise<NetworkPlan> => {
	const byId = new Map(servers.map((server) => [server.id, server]));
	const changes: NetworkFileChange[] = [];
	const problems: NetworkPlanProblem[] = [];

	const add = (server: Server, role: NetworkFileChange['role'], edits: (FileEdit | null)[]) => {
		for (const edit of edits) {
			if (!edit) continue;
			changes.push({
				...edit,
				serverId: server.id,
				serverName: server.name,
				directory: server.directory,
				label: edit.target === CHECKED_PORT_TARGET ? 'mserve.json' : edit.target,
				role,
			});
		}
	};
	const attempt = async (server: Server, work: () => Promise<void>) => {
		try {
			await work();
		} catch (error) {
			problems.push({
				serverId: server.id,
				serverName: server.name,
				message: getErrorMessage(error, 'Its config files could not be read.'),
			});
		}
	};

	const proxy = network.proxyServerId ? byId.get(network.proxyServerId) : undefined;
	const proxyKind = proxy ? resolveProxyKind(proxy) : null;
	const result = (aliases: Map<string, string>, proxyConfig: ProxyConfig | null): NetworkPlan => ({
		changes,
		problems,
		aliases,
		proxyKind,
		proxyConfig,
	});

	let configText: string | null = null;
	let proxyConfig: ProxyConfig | null = null;
	if (proxy && proxyKind) {
		await attempt(proxy, async () => {
			configText = await readOptionalManagedFile(proxy.directory, PROXY_CONFIG_FILES[proxyKind]);
			try {
				proxyConfig = readProxyConfig(proxyKind, configText);
			} catch (error) {
				throw new Error(
					`${PROXY_CONFIG_FILES[proxyKind]} can't be read, so nothing is changed until it is fixed: ${getErrorMessage(error, String(error))}`,
				);
			}
		});
		// Without the proxy's config there is no knowing what the backends need.
		if (!proxyConfig) return result(new Map(), null);
	} else if (proxy) {
		problems.push({ serverId: proxy.id, serverName: proxy.name, message: `${proxy.name} is not a proxy.` });
		return result(new Map(), null);
	}

	const config = proxyConfig as ProxyConfig | null;
	const { aliases, removed: removedAliases } = resolveAliases(network, servers, proxyKind, config);
	const members = [...network.members]
		.sort((left, right) => left.tryIndex - right.tryIndex)
		.flatMap((member): [NetworkMember, Server][] => {
			const server = byId.get(member.serverId);
			return server ? [[member, server]] : [];
		});

	if (proxy && proxyKind && config && !removalsOnly) {
		for (const [member, server] of members) {
			await attempt(server, async () => {
				add(
					server,
					'backend',
					planBackendJoin(server, member, await readBackendFiles(server), {
						proxy: proxyKind,
						proxyOnlineMode: config.onlineMode,
						secret: network.forwarding.secret,
					}),
				);
			});
		}
	}

	if (proxy && proxyKind && config) {
		if (proxyKind === 'velocity' && !removalsOnly) {
			await attempt(proxy, async () => {
				const current = (await readServerNetworkFile(proxy.directory, FORWARDING_SECRET_FILE)).content ?? null;
				if (current !== null && current.trim() === network.forwarding.secret) return;
				add(proxy, 'proxy', [
					{
						target: FORWARDING_SECRET_FILE,
						method: 'network',
						before: current,
						after: `${network.forwarding.secret}\n`,
						summary: [current === null ? 'Created' : 'New forwarding secret'],
					},
				]);
			});
		}
		await attempt(proxy, async () => {
			const after = buildProxyConfig(
				proxyKind,
				configText,
				{
					port: network.basePort,
					members: members.map(([member]) => ({
						alias: aliases.get(member.serverId) as string,
						address: addressOf(member),
						inTry: member.inTry,
					})),
					removed: removedAliases,
				},
				removalsOnly,
			);
			if (after !== null && after !== configText) {
				add(proxy, 'proxy', [
					{
						target: PROXY_CONFIG_FILES[proxyKind],
						method: 'managed',
						before: configText,
						after,
						summary: ['Server list, try order, port and forwarding'],
					},
				]);
			}
			if (!removalsOnly) {
				add(proxy, 'proxy', [buildCheckedPortEdit(await fetchCheckedPort(proxy.directory), network.basePort)]);
			}
		});
	}

	// A backend that has since joined another proxy must keep that one's settings.
	const current = new Set([
		...network.members.map((member) => member.serverId),
		...networks
			.filter((other) => other.id !== network.id && !other.deleting && byId.has(other.proxyServerId ?? ''))
			.flatMap((other) => other.members.map((member) => member.serverId)),
	]);
	for (const entry of network.removed ?? []) {
		const server = byId.get(entry.serverId);
		if (!server || entry.proxyOnly || current.has(entry.serverId)) continue;
		await attempt(server, async () => {
			const files = await readBackendFiles(server);
			const port = entry.original?.port ?? null;
			const free = port !== null && !collectTakenPorts(networks, servers, server.id).has(port);
			add(server, 'removed', planBackendRestore(server, entry.original, free ? port : null, files));
		});
	}

	return result(aliases, config);
};

export type NetworkWriteResult = {
	change: NetworkFileChange;
	/** The server is running: the change waits for its next start. */
	staged: boolean;
	error?: string;
};

type WriteOutcome = { staged?: boolean; warning?: string | null } | undefined;

const writeChange = (change: NetworkFileChange): Promise<WriteOutcome> => {
	if (change.method === 'port') {
		return invoke<WriteOutcome>('set_server_network_port', {
			directory: change.directory,
			port: Number(change.after),
		});
	}
	const write = change.method === 'network' ? writeServerNetworkFile : writeManagedConfigFile;
	// Planned from no file: as empty text, so one created since counts as changed.
	return write(change.directory, change.target, change.after, change.before ?? '');
};

/** Long enough to read when several servers have one. */
const WARNING_VISIBLE_MS = 20_000;

/**
 * Writes each change in turn. One that fails doesn't stop the rest; planning again
 * retries it. A file that changed since it was planned is kept as a backup, and a
 * toast says so.
 */
export const writeNetworkChanges = async (changes: NetworkFileChange[]): Promise<NetworkWriteResult[]> => {
	const results: NetworkWriteResult[] = [];
	for (const change of changes) {
		try {
			const outcome = await writeChange(change);
			results.push({ change, staged: outcome?.staged === true });
			if (outcome?.warning) {
				toast.warning(`${change.serverName}: ${outcome.warning}`, { duration: WARNING_VISIBLE_MS });
			}
		} catch (error) {
			results.push({ change, staged: false, error: getErrorMessage(error, String(error)) });
		}
	}
	return results;
};

/** A member gone from the record, to be dropped and restored by the next plan. */
export const toRemovedMember = (member: NetworkMember, alias: string | null): RemovedMember => ({
	serverId: member.serverId,
	alias: member.alias ?? alias,
	host: member.host,
	port: member.port,
	original: member.original ?? null,
});
