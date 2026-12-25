import React from 'react';
import { getVersion } from '@tauri-apps/api/app';
import { toast } from 'sonner';
import {
	checkForAppUpdate,
	getAppUpdaterSnapshot,
	installAppUpdate,
	isUpdaterAvailable,
	subscribeAppUpdater,
	type AppUpdaterSnapshot,
} from '@/lib/app-updater';

/** The status line under "Current version" for a given updater state. */
export const describeAppUpdate = (isDesktopApp: boolean, snapshot: AppUpdaterSnapshot): string => {
	if (!isDesktopApp) return 'Updater is available in desktop app builds only.';
	if (snapshot.error) return snapshot.error;
	if (snapshot.status === 'checking') return 'Checking for updates...';
	if (snapshot.status === 'downloading') {
		return snapshot.progress === null
			? 'Downloading update...'
			: `Downloading update... ${Math.round(snapshot.progress * 100)}%`;
	}
	if (snapshot.status === 'installing') return 'Installing the update...';
	if (snapshot.status === 'installed') return 'Update installed. Restart MSERVE to finish updating.';
	if (snapshot.available) return `Update ${snapshot.available.version} is available.`;
	if (snapshot.lastCheckedAt !== null) return 'You are on the latest version.';
	return 'Not checked yet.';
};

export const useAppUpdate = () => {
	const snapshot = React.useSyncExternalStore(subscribeAppUpdater, getAppUpdaterSnapshot);
	const isDesktopApp = isUpdaterAvailable();
	const [currentVersion, setCurrentVersion] = React.useState('');
	const [isVersionReady, setIsVersionReady] = React.useState(false);

	React.useEffect(() => {
		if (!isDesktopApp) {
			setCurrentVersion('Web build');
			setIsVersionReady(true);
			return;
		}

		let mounted = true;
		getVersion()
			.then((version) => {
				if (mounted) setCurrentVersion(version);
			})
			.catch(() => {
				if (mounted) setCurrentVersion('Unavailable');
			})
			.finally(() => {
				if (mounted) setIsVersionReady(true);
			});

		return () => {
			mounted = false;
		};
	}, [isDesktopApp]);

	const checkForUpdates = React.useCallback(async () => {
		if (!isDesktopApp) {
			toast.error('Updater is only available in desktop app builds.');
			return;
		}

		const update = await checkForAppUpdate();
		const { error } = getAppUpdaterSnapshot();
		if (error) toast.error(error);
		else if (update) toast.info(`Update ${update.version} is available.`);
		else toast.success('You are on the latest version.');
	}, [isDesktopApp]);

	const installUpdate = React.useCallback(async () => {
		const installed = await installAppUpdate();
		if (installed) {
			toast.success('Update installed. Restart MSERVE to finish updating.');
		} else {
			const { error } = getAppUpdaterSnapshot();
			if (error) toast.error(error);
		}
	}, []);

	return {
		currentVersion,
		isVersionReady,
		isCheckingUpdate: snapshot.status === 'checking',
		isInstallingUpdate: snapshot.status === 'downloading' || snapshot.status === 'installing',
		availableUpdate: snapshot.status === 'installed' ? null : snapshot.available,
		updateMessage: describeAppUpdate(isDesktopApp, snapshot),
		errorMessage: snapshot.error,
		checkForUpdates,
		installUpdate,
	};
};
