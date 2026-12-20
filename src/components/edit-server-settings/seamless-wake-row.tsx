import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';

import { Checkbox } from '@/components/ui/checkbox';
import { SettingsRow } from '@/components/settings/settings-row';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { useNetworks } from '@/data/networks';
import type { Server } from '@/data/servers';
import { PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';
import { getErrorMessage } from '@/lib/utils';

/** Providers that read the PROXY protocol header the relay sends (Paper and its forks). */
export const SEAMLESS_WAKE_PROVIDERS = ['paper', 'purpur', 'folia'] as const;

/** Why seamless wake can't be turned on for `server`, or null when it can. */
export const seamlessWakeUnavailableReason = (server: Server, inNetwork: boolean): string | null => {
	const provider = server.provider?.name?.toLowerCase() ?? '';
	if (!(SEAMLESS_WAKE_PROVIDERS as readonly string[]).includes(provider)) {
		return 'Only Paper, Purpur and Folia servers can wake seamlessly.';
	}
	if (inNetwork) {
		return 'Not for a server in a network: its proxy already holds the players’ connections.';
	}
	return null;
};

/**
 * mserve.json `seamless_wake` for one server, counting a change pending for
 * the next start. `null` while loading.
 */
function useServerSeamlessWake(directory: string) {
	const [enabled, setEnabledState] = React.useState<boolean | null>(null);
	const [busy, setBusy] = React.useState(false);
	const { refresh: refreshPending } = usePendingSettings();

	React.useEffect(() => {
		let active = true;
		setEnabledState(null);
		invoke<boolean>('get_server_seamless_wake', { directory })
			.then((value) => {
				if (active) setEnabledState(value === true);
			})
			// The backend's default: off.
			.catch(() => {
				if (active) setEnabledState(false);
			});
		return () => {
			active = false;
		};
	}, [directory]);

	const setEnabled = React.useCallback(
		async (next: boolean) => {
			setBusy(true);
			try {
				const outcome = await invoke<{ staged: boolean } | undefined>('set_server_seamless_wake', {
					directory,
					enabled: next,
				});
				setEnabledState(next);
				if (outcome?.staged) toast.success(PENDING_SAVE_MESSAGE);
				await refreshPending();
			} catch (err) {
				toast.error(getErrorMessage(err, 'Could not change seamless wake.'));
			} finally {
				setBusy(false);
			}
		},
		[directory, refreshPending],
	);

	return { enabled, busy, setEnabled };
}

/**
 * The "Seamless wake" row in Sleep mode. Like the rest of that section it saves
 * at once; while the server runs, the change waits for the next start.
 */
export const SeamlessWakeRow: React.FC<{ server: Server; disabled: boolean }> = ({ server, disabled }) => {
	const { networks } = useNetworks();
	const { isMservePending } = usePendingSettings();
	const seamless = useServerSeamlessWake(server.directory);

	const inNetwork = networks.some(
		(network) =>
			network.proxyServerId === server.id || network.members.some((member) => member.serverId === server.id),
	);
	const unavailable = seamlessWakeUnavailableReason(server, inNetwork);
	const checked = seamless.enabled === true;

	return (
		<SettingsRow
			title='Seamless wake'
			htmlFor='edit-seamless-wake'
			titleAddon={<PendingBadge show={isMservePending('seamless_wake')} />}
			description={
				unavailable ??
				'A player who joins while the server sleeps waits on the loading screen as it starts, then lands in the world, instead of being asked to rejoin. mserve passes every connection through to the server while it runs. Takes effect on the next start.'
			}
			control={
				<Checkbox
					id='edit-seamless-wake'
					checked={checked}
					// Still turnable off when it was on before the server became ineligible.
					disabled={disabled || seamless.busy || seamless.enabled === null || (unavailable !== null && !checked)}
					onCheckedChange={(value) => void seamless.setEnabled(value === true)}
				/>
			}
		/>
	);
};
