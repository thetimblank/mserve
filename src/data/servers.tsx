import React from 'react';
import { toast } from 'sonner';
import { type SyncedMserveConfig, syncMserveJsonWithRepair, syncServerMserveJson } from '@/lib/mserve-sync';
import { mapSyncedConfigToServer } from '@/lib/mserve-server-mapper';
import { createProvider } from '@/lib/server-provider';
import { hasLocalStorage, readStoredJson, writeStoredString } from '@/lib/local-storage';
import { getErrorMessage } from '@/lib/utils';
import { normalizeBackupPolicy, normalizeBackupScope, normalizeRamMode } from '@/lib/mserve-schema';
import { normalizeWhitelistJoinPrompt } from '@/lib/join-prompts';
import {
	mergeStatsPatch,
	normalizeServer,
	normalizeTelemetryHost,
	normalizeTelemetryPort,
	sameProvider,
	sameStats,
	sameStringList,
	type Server,
	type ServerUpdate,
} from './server-model';
import { type ServerStatus } from './server-status';

export {
	canForceKillStatus,
	canRestartStatus,
	canSleepServer,
	canStartStatus,
	canStopStatus,
	forceKillActionLabel,
	isRunningStatus,
	isStoppedStatus,
	SERVER_STATUS_META,
	type ServerStatus,
	startActionLabel,
	stopActionLabel,
} from './server-status';
export { type Server, type ServerContentItem, type ServerUpdate } from './server-model';

export type { AutoBackupMode, BackupPolicy, BackupScopeItem } from '@/lib/mserve-schema';

interface ServersContextValue {
	servers: Server[];
	isReady: boolean;
	addServer: (server: Server) => string;
	upsertServer: (server: Server) => string;
	resetServers: () => void;
	updateServer: (id: string, update: ServerUpdate) => void;
	/** Takes a server out of the list. Say `folderDeleted` only when its files are gone too. */
	removeServer: (id: string, options?: { folderDeleted?: boolean }) => void;
	/** Whether this session deleted the server's folder, rather than only forgetting it. */
	wasServerDeleted: (id: string) => boolean;
	setServerStatus: (id: string, status: ServerStatus) => void;
	updateServerStats: (id: string, stats: Partial<Server['stats']>) => void;
	getServerById: (id: string) => Server | undefined;
	/**
	 * Re-reads a server's mserve.json (no repair prompt) and takes its values,
	 * e.g. after a start applied settings that were pending.
	 */
	reloadServerConfig: (id: string) => Promise<void>;
}

/** Whether mserve.json (as synced) holds settings `server` doesn't have. */
const hasSyncedConfigChanged = (server: Server, config: SyncedMserveConfig): boolean => {
	const configProvider = createProvider(config.provider, {
		file: config.file,
	});
	return (
		server.file !== config.file ||
		server.ram !== config.ram ||
		server.ram_mode !== normalizeRamMode(config.ram_mode) ||
		server.storage_limit !== config.storage_limit ||
		server.auto_backup_interval !== config.auto_backup_interval ||
		server.backup_policy !== normalizeBackupPolicy(config.backup_policy) ||
		server.backup_max_count !== config.backup_max_count ||
		server.backup_max_age_days !== config.backup_max_age_days ||
		!sameStringList(server.backup_scope, normalizeBackupScope(config.backup_scope)) ||
		server.auto_restart !== config.auto_restart ||
		server.sleep_enabled !== config.sleep_enabled ||
		server.sleep_idle_minutes !== config.sleep_idle_minutes ||
		server.sleep_motd !== config.sleep_motd ||
		normalizeWhitelistJoinPrompt(server.whitelist_join_prompt) !==
			normalizeWhitelistJoinPrompt(config.whitelist_join_prompt) ||
		(server.java_installation ?? '') !== (config.java_installation ?? '') ||
		!sameStringList(server.auto_backup, config.auto_backup) ||
		!sameStringList(server.custom_flags, config.custom_flags) ||
		!sameProvider(server.provider, configProvider) ||
		normalizeTelemetryHost(server.telemetry_host) !== normalizeTelemetryHost(config.telemetry_host) ||
		normalizeTelemetryPort(server.telemetry_port) !== normalizeTelemetryPort(config.telemetry_port)
	);
};

const STORAGE_KEY = 'mserve.servers.v4';
let memoryStore: Server[] | null = null;

const loadServers = (): Server[] => {
	if (!hasLocalStorage()) return memoryStore ?? [];

	const parsed = readStoredJson(STORAGE_KEY);
	if (!Array.isArray(parsed)) return [];
	// Runtime state is never trusted from storage: the backend supervisor is
	// authoritative, and a stale persisted "online" (e.g. after the app was
	// end-tasked) would show phantom running servers until the first sync.
	return (parsed as Server[]).map((server) => normalizeServer({ ...server, status: 'offline' }));
};

/**
 * Persisted shape: everything durable, minus live runtime state. `status` and
 * the live stats are re-derived from the backend after startup, and skipping
 * them means telemetry ticks (every few seconds per running server) don't
 * rewrite localStorage at all.
 */
const toPersistedServer = (server: Server) => {
	const { status: _status, stats, ...durable } = server;
	return {
		...durable,
		stats: {
			worlds_size_bytes: stats.worlds_size_bytes,
			backups_size_bytes: stats.backups_size_bytes,
		},
	};
};

const saveServers = (servers: Server[], serialized: string): void => {
	if (!hasLocalStorage()) {
		memoryStore = servers;
		return;
	}
	writeStoredString(STORAGE_KEY, serialized);
};

const updateServerInList = (servers: Server[], id: string, updater: (server: Server) => Server) =>
	servers.map((server) => (server.id === id ? updater(server) : server));

const ServersContext = React.createContext<ServersContextValue | undefined>(undefined);

export const ServersProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
	const [servers, setServers] = React.useState<Server[]>([]);
	const [isReady, setIsReady] = React.useState(false);
	const lastPersistedRef = React.useRef<string | null>(null);
	const serversRef = React.useRef(servers);
	serversRef.current = servers;

	React.useEffect(() => {
		setServers(loadServers());
		setIsReady(true);
	}, []);

	React.useEffect(() => {
		if (!isReady) return;
		const serialized = JSON.stringify(servers.map(toPersistedServer));
		if (serialized === lastPersistedRef.current) return;
		lastPersistedRef.current = serialized;
		saveServers(servers, serialized);
	}, [servers, isReady]);

	// One disk sync per mount, over the servers loaded from storage. It must not
	// depend on `servers`: every applied config (or any status/telemetry update)
	// changes it, and re-running the effect's cleanup would cancel the sweep
	// before the remaining servers were synced.
	React.useEffect(() => {
		if (!isReady) return;

		let active = true;

		const syncServerFromDisk = async (server: Server) => {
			const synced = await syncMserveJsonWithRepair(
				server.directory,
				(fallback) => ({
					...server,
					file: server.file || fallback.file,
					provider: server.provider ?? createProvider(fallback.provider),
					telemetry_host: server.telemetry_host ?? fallback.telemetry_host,
					telemetry_port: server.telemetry_port ?? fallback.telemetry_port,
				}),
				server.id,
			);
			if (!synced) {
				toast.error(`Skipped rebuild for ${server.name} because setup was cancelled.`);
				return;
			}
			if (!active) return;

			const config = synced.config;
			if (!hasSyncedConfigChanged(server, config)) return;

			setServers((prev) =>
				prev.map((candidate) => {
					if (candidate.id !== server.id) {
						return candidate;
					}

					return normalizeServer({ ...candidate, ...mapSyncedConfigToServer(config) });
				}),
			);
		};

		void (async () => {
			for (const server of serversRef.current) {
				if (!active) return;
				try {
					await syncServerFromDisk(server);
				} catch (err) {
					const message = getErrorMessage(err, 'Failed to sync mserve.json.');
					toast.error(`${server.name}: ${message}`);
				}
			}
		})();

		return () => {
			active = false;
		};
	}, [isReady]);

	/** Ids whose folder this session deleted. */
	const deletedIdsRef = React.useRef(new Set<string>());

	const addServer = React.useCallback((server: Server) => {
		const normalized = normalizeServer(server);
		const id = normalized.id;
		deletedIdsRef.current.delete(id);
		setServers((prev) => {
			if (prev.some((item) => item.id === id)) {
				return prev;
			}
			return [...prev, normalized];
		});
		return id;
	}, []);

	const upsertServer = React.useCallback((server: Server) => {
		const normalized = normalizeServer(server);
		const id = normalized.id;
		deletedIdsRef.current.delete(id);
		setServers((prev) => {
			const existing = prev.findIndex((item) => item.id === id);
			if (existing === -1) return [...prev, normalized];
			return prev.map((item, index) => (index === existing ? normalized : item));
		});
		return id;
	}, []);

	const resetServers = React.useCallback(() => {
		setServers([]);
	}, []);

	const updateServer = React.useCallback((id: string, update: ServerUpdate) => {
		setServers((prev) =>
			updateServerInList(prev, id, (server) =>
				normalizeServer({
					...server,
					...update,
					stats: {
						...server.stats,
						...update.stats,
					},
				}),
			),
		);
	}, []);

	const removeServer = React.useCallback((id: string, options?: { folderDeleted?: boolean }) => {
		if (options?.folderDeleted) deletedIdsRef.current.add(id);
		else deletedIdsRef.current.delete(id);
		setServers((prev) => prev.filter((server) => server.id !== id));
	}, []);
	const wasServerDeleted = React.useCallback((id: string) => deletedIdsRef.current.has(id), []);

	const setServerStatus = React.useCallback((id: string, status: ServerStatus) => {
		setServers((prev) => {
			let changed = false;
			const next = updateServerInList(prev, id, (server) => {
				if (server.status === status) {
					return server;
				}
				changed = true;
				return {
					...server,
					status,
				};
			});

			return changed ? next : prev;
		});
	}, []);

	const updateServerStats = React.useCallback((id: string, stats: Partial<Server['stats']>) => {
		setServers((prev) => {
			let changed = false;
			const next = updateServerInList(prev, id, (server) => {
				const mergedStats = mergeStatsPatch(server.stats, stats);
				if (sameStats(server.stats, mergedStats)) {
					return server;
				}

				changed = true;
				return {
					...server,
					stats: mergedStats,
				};
			});

			return changed ? next : prev;
		});
	}, []);

	const getServerById = React.useCallback(
		(id: string) => servers.find((server) => server.id === id),
		[servers],
	);

	const reloadServerConfig = React.useCallback(async (id: string) => {
		const server = serversRef.current.find((candidate) => candidate.id === id);
		if (!server) return;
		const synced = await syncServerMserveJson(server.directory, server.id);
		const config = synced.config;
		if (synced.status !== 'synced' || !config) return;
		setServers((prev) =>
			updateServerInList(prev, id, (candidate) =>
				hasSyncedConfigChanged(candidate, config)
					? normalizeServer({ ...candidate, ...mapSyncedConfigToServer(config) })
					: candidate,
			),
		);
	}, []);

	const value: ServersContextValue = {
		servers,
		isReady,
		addServer,
		upsertServer,
		resetServers,
		updateServer,
		removeServer,
		wasServerDeleted,
		setServerStatus,
		updateServerStats,
		getServerById,
		reloadServerConfig,
	};

	return <ServersContext.Provider value={value}>{children}</ServersContext.Provider>;
};

export const useServers = () => {
	const context = React.useContext(ServersContext);
	if (!context) {
		throw new Error('useServers must be used within a ServersProvider');
	}
	return context;
};
