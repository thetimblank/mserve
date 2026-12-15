import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';

import { getErrorMessage } from '@/lib/utils';

export type ServerRcon = {
	/** Whether mserve manages RCON for this server. `null` while loading. */
	enabled: boolean | null;
	busy: boolean;
	/** Turns mserve's use of RCON on/off. Resolves true once saved. */
	setEnabled: (next: boolean) => Promise<boolean>;
};

/**
 * mserve.json `rcon_enabled` for one server. On (the default), mserve turns
 * RCON on at every start and uses it for TPS, the players panel and reaching a
 * server it didn't start. Off, it turns RCON off once and leaves the RCON keys
 * in server.properties to the user.
 */
export function useServerRcon(directory: string): ServerRcon {
	const [enabled, setEnabledState] = React.useState<boolean | null>(null);
	const [busy, setBusy] = React.useState(false);

	React.useEffect(() => {
		let active = true;
		setEnabledState(null);
		invoke<boolean>('get_server_rcon', { directory })
			.then((value) => {
				if (active) setEnabledState(value);
			})
			// The backend's default: mserve manages RCON.
			.catch(() => {
				if (active) setEnabledState(true);
			});
		return () => {
			active = false;
		};
	}, [directory]);

	const setEnabled = React.useCallback(
		async (next: boolean) => {
			setBusy(true);
			try {
				await invoke('set_server_rcon', { directory, enabled: next });
				setEnabledState(next);
				return true;
			} catch (err) {
				toast.error(getErrorMessage(err, 'Failed to change RCON.'));
				return false;
			} finally {
				setBusy(false);
			}
		},
		[directory],
	);

	return { enabled, busy, setEnabled };
}
