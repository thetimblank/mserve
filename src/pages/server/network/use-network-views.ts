/** What the Network tab reads from disk: the differences left to write, and what waits for a restart. */
import React from 'react';
import { listen } from '@tauri-apps/api/event';

import type { Server } from '@/data/servers';
import { useNetworkSync } from '@/data/network-sync';
import type { ManagedNetwork } from '@/lib/network-schema';
import { planNetwork, type NetworkPlan } from '@/lib/network/plan';
import { PROXY_CONFIG_FILES } from '@/lib/network/proxy-config';
import { fetchPendingSettings, isJvmRunningStatus, type PendingSettings } from '@/lib/pending-settings';

/** Counts lifecycle changes of the given server folders: a start applies what was pending. */
export const useRuntimeChanges = (directories: string[]) => {
	const [count, setCount] = React.useState(0);
	const key = directories.join('\n');

	React.useEffect(() => {
		const watched = new Set(key.split('\n'));
		let active = true;
		const unlisten = listen<{ directory: string }>('server-runtime-state', (event) => {
			if (active && watched.has(event.payload.directory)) setCount((value) => value + 1);
		});
		return () => {
			active = false;
			void unlisten.then((stop) => stop());
		};
	}, [key]);

	return count;
};

/** The server fields a plan depends on: telemetry samples must not re-read every file. */
const serversKey = (servers: Server[]) =>
	JSON.stringify(
		servers.map((server) => [
			server.id,
			server.directory,
			server.name,
			server.telemetry_port,
			server.provider.name,
			server.provider.minecraft_version,
			isJvmRunningStatus(server.status),
		]),
	);

/** What differs between the network and its servers' files, or `null` until read. */
export const useNetworkPlan = (
	network: ManagedNetwork,
	networks: ManagedNetwork[],
	servers: Server[],
	runtimeChanges: number,
): NetworkPlan | null => {
	const { saveStateOf, revision } = useNetworkSync();
	const saving = saveStateOf(network.id).status === 'saving';
	const [plan, setPlan] = React.useState<NetworkPlan | null>(null);
	const latestRef = React.useRef({ network, networks, servers });
	latestRef.current = { network, networks, servers };
	const key = serversKey(servers);

	React.useEffect(() => {
		// Not while files are being written: half of them would read as different.
		if (saving) return;
		let active = true;
		const latest = latestRef.current;
		void planNetwork(latest.network, latest.networks, latest.servers).then((next) => {
			if (active) setPlan(next);
		});
		return () => {
			active = false;
		};
	}, [network, key, saving, revision, runtimeChanges]);

	return plan;
};

const PROXY_FILES = [...Object.values(PROXY_CONFIG_FILES), 'forwarding.secret'];
const BACKEND_FILES = ['config/paper-global.yml', 'paper.yml', 'spigot.yml'];
const BACKEND_PROPERTIES = ['server-port', 'server-ip', 'online-mode'];

/** Whether something a network writes waits for this server's next start. */
export const hasPendingNetworkChange = (pending: PendingSettings) =>
	Object.keys(pending.files ?? {}).some((file) => PROXY_FILES.includes(file) || BACKEND_FILES.includes(file)) ||
	Object.keys(pending.properties ?? {}).some((key) => BACKEND_PROPERTIES.includes(key)) ||
	pending.mserve?.telemetry_port !== undefined;

/** The ids of the servers with network changes that wait for their next start. */
export const usePendingNetworkServers = (servers: Server[], runtimeChanges: number) => {
	const { revision } = useNetworkSync();
	const [ids, setIds] = React.useState<ReadonlySet<string>>(new Set());
	const serversRef = React.useRef(servers);
	serversRef.current = servers;
	const key = servers.map((server) => `${server.id} ${server.directory}`).join('\n');

	React.useEffect(() => {
		let active = true;
		void Promise.all(
			serversRef.current.map(async (server) => {
				try {
					const pending = await fetchPendingSettings(server.directory);
					return pending && hasPendingNetworkChange(pending) ? server.id : null;
				} catch {
					return null;
				}
			}),
		).then((found) => {
			if (active) setIds(new Set(found.filter((id): id is string => id !== null)));
		});
		return () => {
			active = false;
		};
	}, [key, revision, runtimeChanges]);

	return ids;
};
