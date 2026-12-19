/**
 * The pending settings of the server whose Settings tab is open: fetched on
 * mount, after each save that may stage something (`refresh`), and on every
 * `server-runtime-state` of that server (a start applies the set). Components
 * read it to show the pending value and a "Pending" badge in place of the saved one.
 */
import React from 'react';
import { listen } from '@tauri-apps/api/event';

import type { Server } from '@/data/servers';
import type { Provider } from '@/lib/mserve-schema';
import {
	discardPendingSettings,
	fetchPendingSettings,
	isPendingFile,
	isPendingListRow,
	NO_PENDING_SETTINGS,
	type PendingSettings,
	resolvePendingProviderFields,
	resolvePendingSectionIds,
} from '@/lib/pending-settings';

type PendingSettingsContextValue = {
	pending: PendingSettings;
	refresh: () => Promise<void>;
	discard: () => Promise<void>;
	isMservePending: (key: string) => boolean;
	isPropertyPending: (key: string) => boolean;
	/** A config file has staged changes (whole, or some of its rows). */
	isFilePending: (fileName: string) => boolean;
	/** A player list row, as the editor shows it, has a staged change. */
	isListRowPending: (fileName: string, values: Record<string, string | undefined>) => boolean;
	isJarPending: boolean;
	/** Provider fields a pending provider changes. */
	pendingProviderFields: ReadonlySet<keyof Provider>;
	/** Settings section ids with pending changes. */
	pendingSectionIds: ReadonlySet<string>;
};

const noop = async () => {};

const EMPTY: PendingSettingsContextValue = {
	pending: NO_PENDING_SETTINGS,
	refresh: noop,
	discard: noop,
	isMservePending: () => false,
	isPropertyPending: () => false,
	isFilePending: () => false,
	isListRowPending: () => false,
	isJarPending: false,
	pendingProviderFields: new Set(),
	pendingSectionIds: new Set(),
};

const PendingSettingsContext = React.createContext<PendingSettingsContextValue>(EMPTY);

/** Outside a provider (a component rendered on its own), nothing is pending. */
export const usePendingSettings = () => React.useContext(PendingSettingsContext);

type RuntimeStateEvent = { directory: string };

export const PendingSettingsProvider: React.FC<{ server: Server; children: React.ReactNode }> = ({
	server,
	children,
}) => {
	const directory = server.directory;
	const [pending, setPending] = React.useState<PendingSettings>(NO_PENDING_SETTINGS);

	const refresh = React.useCallback(async () => {
		try {
			setPending((await fetchPendingSettings(directory)) ?? NO_PENDING_SETTINGS);
		} catch {
			// A missing or unreadable sidecar shows as nothing pending; the next start reports it.
			setPending(NO_PENDING_SETTINGS);
		}
	}, [directory]);

	React.useEffect(() => {
		let active = true;
		void refresh();
		const unlisten = listen<RuntimeStateEvent>('server-runtime-state', (event) => {
			if (active && event.payload.directory === directory) void refresh();
		});
		return () => {
			active = false;
			void unlisten.then((stop) => stop());
		};
	}, [directory, refresh]);

	const discard = React.useCallback(async () => {
		await discardPendingSettings(directory);
		await refresh();
	}, [directory, refresh]);

	const value = React.useMemo<PendingSettingsContextValue>(() => {
		const mserve = pending.mserve ?? {};
		const properties = pending.properties ?? {};
		return {
			pending,
			refresh,
			discard,
			isMservePending: (key) => Object.prototype.hasOwnProperty.call(mserve, key),
			isPropertyPending: (key) => Object.prototype.hasOwnProperty.call(properties, key),
			isFilePending: (fileName) => isPendingFile(pending, fileName),
			isListRowPending: (fileName, values) => isPendingListRow(pending, fileName, values),
			isJarPending: Boolean(pending.jar),
			pendingProviderFields: resolvePendingProviderFields(pending, server.provider),
			pendingSectionIds: resolvePendingSectionIds(pending, server),
		};
	}, [discard, pending, refresh, server]);

	return <PendingSettingsContext.Provider value={value}>{children}</PendingSettingsContext.Provider>;
};
