/** Checks a network for problems. */

import { resolveProviderKind } from '@/lib/server-provider-capabilities';
import { resolveProvider } from '@/lib/server-provider';
import { isStoppedStatus, type Server } from '@/data/servers';
import { type ManagedNetwork } from '@/lib/network-schema';

type NetworkDiagnosticLevel = 'error' | 'warning';

/**
 * `config` diagnostics describe the network itself (wrong topology, port
 * clashes…) and are surfaced persistently in the inspector/canvas. `runtime`
 * diagnostics only reflect the current moment (a server happens to be running)
 * and are surfaced at apply time instead of nagging while users edit.
 */
type NetworkDiagnosticKind = 'config' | 'runtime';

export interface NetworkDiagnostic {
	level: NetworkDiagnosticLevel;
	kind: NetworkDiagnosticKind;
	message: string;
	serverId?: string;
}

export const isLoopbackHost = (host: string): boolean => {
	const value = host.trim().toLowerCase();
	return value === '127.0.0.1' || value === 'localhost' || value === '::1';
};

export const serverMapById = (servers: Server[]) => new Map(servers.map((server) => [server.id, server]));

/**
 * Networks are wired with Velocity modern forwarding (velocity.toml +
 * forwarding.secret + Paper's `proxies.velocity`). A BungeeCord proxy is also a
 * `proxy` kind but uses none of those files, so it can't route a network yet.
 */
export const isVelocityProxy = (server: Pick<Server, 'provider'>): boolean =>
	resolveProvider(server.provider)?.name === 'velocity';

/**
 * Validate a network for problems the UI should surface. `errors` block apply;
 * `warnings` are advisory.
 */
export const diagnoseNetwork = (
	network: ManagedNetwork,
	servers: Server[],
	allNetworks: ManagedNetwork[] = [],
): NetworkDiagnostic[] => {
	const byId = serverMapById(servers);
	const diagnostics: NetworkDiagnostic[] = [];

	const proxy = network.proxyServerId ? byId.get(network.proxyServerId) : undefined;
	if (!network.proxyServerId) {
		diagnostics.push({
			level: 'error',
			kind: 'config',
			message: 'Choose a proxy server to route this network.',
		});
	} else if (!proxy) {
		diagnostics.push({
			level: 'error',
			kind: 'config',
			message: 'The assigned proxy server no longer exists.',
		});
	} else if (!isVelocityProxy(proxy)) {
		diagnostics.push({
			level: 'error',
			kind: 'config',
			message: `${proxy.name} is not a Velocity proxy and cannot route a network (BungeeCord networks aren't supported yet).`,
			serverId: proxy.id,
		});
	} else if (!isStoppedStatus(proxy.status)) {
		diagnostics.push({
			level: 'error',
			kind: 'runtime',
			message: `${proxy.name} is running. Stop it before applying changes.`,
			serverId: proxy.id,
		});
	}

	const seenPorts = new Set<number>();
	for (const member of network.members) {
		const server = byId.get(member.serverId);
		if (!server) {
			diagnostics.push({
				level: 'error',
				kind: 'config',
				message: 'A member server no longer exists and should be removed.',
				serverId: member.serverId,
			});
			continue;
		}

		if (!isStoppedStatus(server.status)) {
			diagnostics.push({
				level: 'error',
				kind: 'runtime',
				message: `${server.name} is running. Stop it before applying changes.`,
				serverId: server.id,
			});
		}

		const kind = resolveProviderKind(server.provider);
		if (kind !== 'plugin') {
			diagnostics.push({
				level: 'warning',
				kind: 'config',
				message: `${server.name} will be routed, but secure player forwarding needs a Paper/Folia backend, so players may need online-mode workarounds.`,
				serverId: server.id,
			});
		}

		if (seenPorts.has(member.port)) {
			diagnostics.push({
				level: 'error',
				kind: 'config',
				message: `Port ${member.port} is assigned to more than one backend.`,
				serverId: server.id,
			});
		}
		seenPorts.add(member.port);

		const otherNetwork = allNetworks.find(
			(candidate) =>
				candidate.id !== network.id &&
				candidate.members.some((other) => other.serverId === member.serverId),
		);
		if (otherNetwork) {
			diagnostics.push({
				level: 'warning',
				kind: 'config',
				message: `${server.name} is also a member of "${otherNetwork.name}". Applying one network overwrites the other's port and forwarding config.`,
				serverId: server.id,
			});
		}
	}

	return diagnostics;
};

/** Config-level errors that make the network unapplicable no matter what. */
export const networkHasBlockingErrors = (diagnostics: NetworkDiagnostic[]): boolean =>
	diagnostics.some((diagnostic) => diagnostic.kind === 'config' && diagnostic.level === 'error');

/** Diagnostics that only block right now (running servers). Shown at apply time. */
export const getNetworkRuntimeBlockers = (diagnostics: NetworkDiagnostic[]): NetworkDiagnostic[] =>
	diagnostics.filter((diagnostic) => diagnostic.kind === 'runtime' && diagnostic.level === 'error');

/** Diagnostics worth showing while editing (everything except runtime state). */
export const getNetworkConfigDiagnostics = (diagnostics: NetworkDiagnostic[]): NetworkDiagnostic[] =>
	diagnostics.filter((diagnostic) => diagnostic.kind === 'config');
