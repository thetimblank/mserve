import { invoke, isTauri } from '@tauri-apps/api/core';
import { check, type DownloadEvent, type Update } from '@tauri-apps/plugin-updater';
import { getErrorMessage } from '@/lib/utils';

/**
 * One app-wide updater state, shared by the launch check
 * (`components/app-update-notifier.tsx`) and Settings > Updates, so a check made in one
 * place shows in the other and two checks never run at once.
 *
 * The backend has its own last-resort path for a frontend that never boots
 * (`src-tauri/src/app/update_rescue.rs`); this module is the normal flow.
 */

export type AppUpdaterStatus = 'idle' | 'checking' | 'downloading' | 'installing' | 'installed';

export type AppUpdaterSnapshot = {
	status: AppUpdaterStatus;
	/** The newer release the last check found, if any. */
	available: Update | null;
	/** When the last check finished (ms since epoch), or null if none has. */
	lastCheckedAt: number | null;
	/** Message of the last failed check or install, cleared by the next attempt. */
	error: string | null;
	/** Download progress from 0 to 1, or null when the size isn't known yet. */
	progress: number | null;
};

let snapshot: AppUpdaterSnapshot = {
	status: 'idle',
	available: null,
	lastCheckedAt: null,
	error: null,
	progress: null,
};

const listeners = new Set<() => void>();
let inFlightCheck: Promise<Update | null> | null = null;

const setSnapshot = (next: Partial<AppUpdaterSnapshot>) => {
	snapshot = { ...snapshot, ...next };
	for (const listener of listeners) listener();
};

export const subscribeAppUpdater = (listener: () => void) => {
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
	};
};

export const getAppUpdaterSnapshot = () => snapshot;

/** True when running inside the desktop app, where the updater plugin exists. */
export const isUpdaterAvailable = () => isTauri();

/**
 * Checks the release endpoint. Resolves to the newer release or null. Never rejects:
 * a failure is stored in `error` and resolves to null, so callers decide whether to
 * show it. Concurrent calls share one request.
 */
export const checkForAppUpdate = (): Promise<Update | null> => {
	if (!isUpdaterAvailable()) return Promise.resolve(null);
	if (snapshot.status !== 'idle' && snapshot.status !== 'checking') {
		return Promise.resolve(snapshot.available);
	}
	if (inFlightCheck) return inFlightCheck;

	setSnapshot({ status: 'checking', error: null });
	inFlightCheck = check()
		.then((update) => {
			setSnapshot({ status: 'idle', available: update, lastCheckedAt: Date.now() });
			return update;
		})
		.catch((err: unknown) => {
			setSnapshot({
				status: 'idle',
				lastCheckedAt: Date.now(),
				error: getErrorMessage(err, 'Failed to check for updates.'),
			});
			return null;
		})
		.finally(() => {
			inFlightCheck = null;
		});
	return inFlightCheck;
};

/**
 * Downloads and installs the update found by the last check. Resolves true once it is
 * installed. On Windows the installer closes mserve and starts the new version, so this
 * may never resolve there, and running servers are stopped properly between the download
 * and the install. Never rejects: a failure is stored in `error`.
 */
export const installAppUpdate = async (): Promise<boolean> => {
	const update = snapshot.available;
	if (!update || snapshot.status === 'downloading' || snapshot.status === 'installing') return false;

	let total = 0;
	let received = 0;
	setSnapshot({ status: 'downloading', error: null, progress: null });
	try {
		await update.download((event: DownloadEvent) => {
			if (event.event === 'Started') {
				total = event.data.contentLength ?? 0;
			} else if (event.event === 'Progress') {
				received += event.data.chunkLength;
				if (total > 0) setSnapshot({ progress: Math.min(received / total, 1) });
			} else if (event.event === 'Finished') {
				setSnapshot({ progress: 1 });
			}
		});
		setSnapshot({ status: 'installing', progress: null });
		// Returns once the servers have saved and stopped (at once where installing
		// doesn't close mserve).
		await invoke('stop_servers_for_update');
		await installDownloaded(update);
		setSnapshot({ status: 'installed', progress: null });
		return true;
	} catch (err) {
		setSnapshot({
			status: 'idle',
			progress: null,
			error: getErrorMessage(err, 'Failed to install update.'),
		});
		return false;
	}
};

const installDownloaded = async (update: Update) => {
	try {
		await update.install();
	} catch (err) {
		// Lets servers be started again. True when they had been stopped for this.
		const stopped = await invoke<boolean>('resume_after_failed_update').catch(() => false);
		const message = getErrorMessage(err, 'Failed to install update.');
		throw new Error(stopped ? `${message} Servers that were running are stopped now.` : message);
	}
};

/** Test-only: put the store back to its first-launch state. */
export const resetAppUpdaterForTests = () => {
	inFlightCheck = null;
	snapshot = { status: 'idle', available: null, lastCheckedAt: null, error: null, progress: null };
	for (const listener of listeners) listener();
};
