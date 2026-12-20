import React from 'react';
import { useNavigate } from 'react-router-dom';
import { toast } from 'sonner';
import { checkForAppUpdate, isUpdaterAvailable } from '@/lib/app-updater';

/** Long enough that the launch check doesn't compete with startup work. */
export const FIRST_UPDATE_CHECK_DELAY_MS = 15_000;
/** People leave mserve open for days to keep their servers up. */
export const UPDATE_RECHECK_INTERVAL_MS = 6 * 60 * 60 * 1000;

/**
 * Checks for a new mserve release shortly after launch and every few hours, and shows a
 * toast once per new version that links to Settings > Updates, where it is installed
 * (with the running-servers warning). Renders nothing.
 */
export const AppUpdateNotifier: React.FC = () => {
	const navigate = useNavigate();
	const announcedVersion = React.useRef<string | null>(null);

	React.useEffect(() => {
		if (!isUpdaterAvailable()) return;

		let cancelled = false;
		const run = async () => {
			const update = await checkForAppUpdate();
			if (cancelled || !update || announcedVersion.current === update.version) return;
			announcedVersion.current = update.version;
			toast.info(`MSERVE ${update.version} is available`, {
				id: 'app-update-available',
				description: 'Open Settings > Updates to install it.',
				duration: 20_000,
				action: {
					label: 'View update',
					onClick: () => navigate({ pathname: '/settings', hash: 'updates' }),
				},
			});
		};

		const first = window.setTimeout(() => void run(), FIRST_UPDATE_CHECK_DELAY_MS);
		const recheck = window.setInterval(() => void run(), UPDATE_RECHECK_INTERVAL_MS);
		return () => {
			cancelled = true;
			window.clearTimeout(first);
			window.clearInterval(recheck);
		};
	}, [navigate]);

	return null;
};
