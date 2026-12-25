/**
 * Writes network edits to the servers' config files as they are made, one write
 * at a time, and keeps the outcome per network (the Network tab shows it, and a
 * save survives leaving the tab). Also drops references to servers that left
 * mserve, whichever page is open; only a deleted folder leads to config writes.
 */
import React from 'react';
import { toast } from 'sonner';

import type { AutoSaveStatus } from '@/hooks/use-auto-save';
import { useNetworks } from '@/data/networks';
import { useServers } from '@/data/servers';
import { normalizeNetwork, type ManagedNetwork } from '@/lib/network-schema';
import { findKeptOriginal, pruneNetwork } from '@/lib/network/membership';
import { planNetwork, writeNetworkChanges, type NetworkFileChange } from '@/lib/network/plan';

/** How long "Saved" stays up after a save. */
const SAVED_VISIBLE_MS = 2500;

export type NetworkSaveState = { status: AutoSaveStatus; error: string | null };

const IDLE: NetworkSaveState = { status: 'idle', error: null };

type NetworkSyncContextValue = {
	saveStateOf: (networkId: string) => NetworkSaveState;
	/** Changes a network's record, then writes what differs. Rejects when a write failed. */
	editNetwork: (networkId: string, update: (network: ManagedNetwork) => ManagedNetwork) => Promise<void>;
	createNetwork: (network: ManagedNetwork) => Promise<void>;
	/** Writes whatever differs from the record: the retry of a failed save. */
	syncNetwork: (networkId: string) => Promise<void>;
	/** Counts finished writes, so views of the files read them again. */
	revision: number;
	/** Servers taken out of a network since the app started. */
	removedFrom: (networkId: string) => string[];
};

const NetworkSyncContext = React.createContext<NetworkSyncContextValue | undefined>(undefined);

const describeFailures = (
	problems: { serverName: string; message: string }[],
	failed: { change: NetworkFileChange; error?: string }[],
) =>
	[
		...problems.map((problem) => `${problem.serverName}: ${problem.message}`),
		...failed.map(({ change, error }) => `${change.serverName}, ${change.label}: ${error}`),
	].join(' ');

export const NetworkSyncProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
	const { networks, isReady: networksReady, addNetwork, updateNetwork, removeNetwork } = useNetworks();
	const { servers, isReady: serversReady, updateServer, wasServerDeleted } = useServers();
	const [states, setStates] = React.useState<Record<string, NetworkSaveState>>({});
	const [revision, setRevision] = React.useState(0);
	const [removed, setRemoved] = React.useState<Record<string, string[]>>({});

	// Read by writes that outlive the render that asked for them.
	const networksRef = React.useRef(networks);
	networksRef.current = networks;
	const serversRef = React.useRef(servers);
	serversRef.current = servers;
	const queueRef = React.useRef<Promise<unknown>>(Promise.resolve());
	const savedTimers = React.useRef(new Map<string, number>());

	const setState = React.useCallback((networkId: string, state: NetworkSaveState) => {
		window.clearTimeout(savedTimers.current.get(networkId));
		setStates((current) => ({ ...current, [networkId]: state }));
		if (state.status === 'saved') {
			savedTimers.current.set(
				networkId,
				window.setTimeout(() => setStates((current) => ({ ...current, [networkId]: IDLE })), SAVED_VISIBLE_MS),
			);
		}
	}, []);

	/** Replaces a record at once, so the write queued right after sees it. */
	const replaceRecord = React.useCallback(
		(next: ManagedNetwork) => {
			networksRef.current = networksRef.current.map((network) => (network.id === next.id ? next : network));
			updateNetwork(next.id, () => next);
		},
		[updateNetwork],
	);

	const changeRecord = React.useCallback(
		(networkId: string, update: (network: ManagedNetwork) => ManagedNetwork) => {
			const current = networksRef.current.find((network) => network.id === networkId);
			if (!current) return;
			replaceRecord(normalizeNetwork({ ...update(current), updated_at: new Date().toISOString() }));
		},
		[replaceRecord],
	);

	const dropRecord = React.useCallback(
		(networkId: string) => {
			networksRef.current = networksRef.current.filter((network) => network.id !== networkId);
			removeNetwork(networkId);
		},
		[removeNetwork],
	);

	const write = React.useCallback(
		async (networkId: string, removalsOnly: boolean) => {
			const network = networksRef.current.find((candidate) => candidate.id === networkId);
			if (!network) return;
			setState(networkId, { status: 'saving', error: null });
			try {
				const plan = await planNetwork(network, networksRef.current, serversRef.current, {
					removalsOnly: removalsOnly || network.deleting,
				});
				const results = await writeNetworkChanges(plan.changes);
				for (const { change, staged, error } of results) {
					if (change.method !== 'port' || staged || error) continue;
					updateServer(change.serverId, { telemetry_port: Number(change.after) });
				}

				const failed = results.filter((result) => result.error);
				const failedServers = new Set([
					...plan.problems.map((problem) => problem.serverId),
					...failed.map((result) => result.change.serverId),
				]);
				// A backend that left is done with once its own files and the proxy's are written.
				const proxyFailed = network.proxyServerId !== null && failedServers.has(network.proxyServerId);
				const done = new Set(
					(network.removed ?? [])
						.filter((entry) => !proxyFailed && !failedServers.has(entry.serverId))
						.map((entry) => entry.serverId),
				);
				changeRecord(networkId, (current) => ({
					...current,
					members: current.members.map((member) => ({
						...member,
						alias: member.alias ?? plan.aliases.get(member.serverId),
					})),
					removed: current.removed?.filter((entry) => !done.has(entry.serverId)),
				}));

				const error = describeFailures(plan.problems, failed);
				if (error) throw new Error(error);
				const after = networksRef.current.find((candidate) => candidate.id === networkId);
				if (after?.deleting && !after.removed?.length) {
					// What a server that left mserve had before is still worth keeping.
					if (after.remembered?.length) {
						changeRecord(networkId, (current) => ({ ...current, proxyServerId: null, deleting: false }));
					} else {
						dropRecord(networkId);
					}
				}
				setState(networkId, { status: 'saved', error: null });
			} catch (caught) {
				const error = caught instanceof Error ? caught.message : String(caught);
				setState(networkId, { status: 'failed', error });
				throw new Error(error);
			} finally {
				setRevision((value) => value + 1);
			}
		},
		[changeRecord, dropRecord, setState, updateServer],
	);

	const syncNetwork = React.useCallback(
		(networkId: string, removalsOnly = false) => {
			const job = queueRef.current.then(() => write(networkId, removalsOnly));
			queueRef.current = job.catch(() => undefined);
			return job;
		},
		[write],
	);

	const rememberRemoved = React.useCallback((before: ManagedNetwork) => {
		const after = networksRef.current.find((network) => network.id === before.id);
		const left = before.members
			.map((member) => member.serverId)
			.filter((serverId) => !after?.members.some((member) => member.serverId === serverId));
		if (left.length === 0) return;
		setRemoved((current) => ({ ...current, [before.id]: [...new Set([...(current[before.id] ?? []), ...left])] }));
	}, []);

	/**
	 * Servers joining `record` bring what other records know of them from before
	 * they were behind a proxy, and leave those records.
	 */
	const claim = React.useCallback(
		(record: ManagedNetwork, joining: Set<string>): ManagedNetwork => {
			if (joining.size === 0) return record;
			const others = networksRef.current.filter((network) => network.id !== record.id);
			const members = record.members.map((member) => {
				if (!joining.has(member.serverId)) return member;
				const kept = findKeptOriginal(others, serversRef.current, member.serverId);
				return kept === undefined ? member : { ...member, original: kept };
			});

			for (const other of others) {
				const knows = (entry: { serverId: string }) => joining.has(entry.serverId);
				if (!other.members.some(knows) && !other.remembered?.some(knows)) continue;
				const next = {
					...other,
					members: other.members.filter((member) => !knows(member)),
					remembered: other.remembered?.filter((entry) => !knows(entry)),
				};
				const empty = !next.members.length && !next.remembered?.length && !next.removed?.length;
				if (empty && !serversRef.current.some((server) => server.id === next.proxyServerId)) {
					dropRecord(other.id);
				} else {
					changeRecord(other.id, () => next);
				}
			}
			return { ...record, members };
		},
		[changeRecord, dropRecord],
	);

	const editNetwork = React.useCallback(
		(networkId: string, update: (network: ManagedNetwork) => ManagedNetwork) => {
			const before = networksRef.current.find((network) => network.id === networkId);
			changeRecord(networkId, (current) => {
				const next = update(current);
				const had = new Set(current.members.map((member) => member.serverId));
				const joining = next.members.filter((member) => !had.has(member.serverId));
				return claim(next, new Set(joining.map((member) => member.serverId)));
			});
			if (before) rememberRemoved(before);
			return syncNetwork(networkId);
		},
		[changeRecord, claim, rememberRemoved, syncNetwork],
	);

	const createNetwork = React.useCallback(
		(network: ManagedNetwork) => {
			const joining = new Set(network.members.map((member) => member.serverId));
			const record = normalizeNetwork(claim(normalizeNetwork(network), joining));
			networksRef.current = [...networksRef.current, record];
			addNetwork(record);
			return syncNetwork(record.id);
		},
		[addNetwork, claim, syncNetwork],
	);

	// Servers that left mserve leave their networks, once both lists have loaded.
	// An empty server list is left alone: it may be lost local data.
	const serverIdsKey = servers.map((server) => server.id).join('\n');
	const firstLookRef = React.useRef(true);
	React.useEffect(() => {
		if (!serversReady || !networksReady || serverIdsKey === '') return;
		const ids = new Set(serverIdsKey.split('\n'));
		const firstLook = firstLookRef.current;
		firstLookRef.current = false;

		for (const network of networksRef.current) {
			const pruned = pruneNetwork(network, (id) => ids.has(id), wasServerDeleted);
			if (!pruned) {
				// A deletion the last session didn't finish.
				if (firstLook && network.deleting) void syncNetwork(network.id).catch(() => undefined);
				continue;
			}
			if (!pruned.next) {
				dropRecord(network.id);
				continue;
			}
			replaceRecord(normalizeNetwork(pruned.next));
			if (!pruned.sync) continue;
			// Only what left is written: other differences wait for the user.
			void syncNetwork(network.id, true).catch((error: unknown) => {
				toast.error(`Could not clean up after a deleted server. ${error instanceof Error ? error.message : error}`);
			});
		}
	}, [serverIdsKey, serversReady, networksReady, syncNetwork, dropRecord, replaceRecord, wasServerDeleted]);

	const value = React.useMemo<NetworkSyncContextValue>(
		() => ({
			saveStateOf: (networkId) => states[networkId] ?? IDLE,
			editNetwork,
			createNetwork,
			syncNetwork: (networkId) => syncNetwork(networkId),
			revision,
			removedFrom: (networkId) => removed[networkId] ?? [],
		}),
		[states, editNetwork, createNetwork, syncNetwork, revision, removed],
	);

	return <NetworkSyncContext.Provider value={value}>{children}</NetworkSyncContext.Provider>;
};

export const useNetworkSync = () => {
	const context = React.useContext(NetworkSyncContext);
	if (!context) throw new Error('useNetworkSync must be used within a NetworkSyncProvider');
	return context;
};
