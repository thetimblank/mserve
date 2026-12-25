import React from 'react';
import {
	checkForAppUpdate,
	getAppUpdaterSnapshot,
	installAppUpdate,
	isUpdaterAvailable,
	subscribeAppUpdater,
} from '@/lib/app-updater';

/**
 * Shown on the "could not finish loading" screen: if this release is broken, a newer one
 * may already fix it, so the user can update without reinstalling by hand. Depends on no
 * context provider, since it renders above all of them.
 */
export const UpdateRescueButton: React.FC = () => {
	const snapshot = React.useSyncExternalStore(subscribeAppUpdater, getAppUpdaterSnapshot);
	const [checked, setChecked] = React.useState(false);

	if (!isUpdaterAvailable()) return null;

	const busy = ['checking', 'downloading', 'installing'].includes(snapshot.status);
	const handleClick = async () => {
		const update = snapshot.available ?? (await checkForAppUpdate());
		setChecked(true);
		if (update) await installAppUpdate();
	};

	let note: string | null = null;
	if (snapshot.error) note = snapshot.error;
	else if (snapshot.status === 'downloading') note = 'Downloading the update...';
	else if (snapshot.status === 'installing') note = 'Stopping any running servers, then installing...';
	else if (snapshot.status === 'installed') note = 'Update installed. Close MSERVE and open it again.';
	else if (checked && !snapshot.available) note = 'No newer version yet. Try again later.';

	return (
		<>
			<button
				type='button'
				disabled={busy || snapshot.status === 'installed'}
				className='rounded-xl border-2 px-4 py-2 text-sm font-medium disabled:opacity-60'
				onClick={() => void handleClick()}>
				{snapshot.status === 'checking' ? 'Checking for updates...' : 'Update MSERVE'}
			</button>
			{note && <p className='basis-full text-sm text-muted-foreground'>{note}</p>}
		</>
	);
};
