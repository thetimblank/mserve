import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { toast } from 'sonner';

import type { PlayitTunnelStateEvent, ServerTunnelInfo, TunnelStatus } from '../server-types';
import type { HostingChoice } from '@/lib/hosting-choice';
import { getErrorMessage } from '@/lib/utils';

export type ServerTunnel = {
	/** Whether tunneling is enabled for this server. */
	enabled: boolean;
	status: TunnelStatus;
	address: string | null;
	error: string | null;
	/** playit's progress text while the tunnel is starting. */
	message: string | null;
	busy: boolean;
	/** mserve.json `hosting_choice` (`null` for a server without one). */
	hostingChoice: HostingChoice | null;
	/** Enables/disables tunneling for this server. Resolves `true` once it took effect. */
	setEnabled: (next: boolean) => Promise<boolean>;
};

/**
 * Drives the per-server playit.gg tunnel: loads the tunnel snapshot, subscribes to
 * `playit-tunnel-state` for this server, and exposes the enable toggle. The global
 * account (claim/connect) is a separate, install-wide concern — see
 * `usePlayitAccount`. All state is owned by the backend; this hook is a thin
 * consumer of its commands + events.
 */
export function useServerTunnel(directory: string): ServerTunnel {
	const [enabled, setEnabledState] = React.useState(false);
	const [status, setStatus] = React.useState<TunnelStatus>('disabled');
	const [address, setAddress] = React.useState<string | null>(null);
	const [error, setError] = React.useState<string | null>(null);
	const [message, setMessage] = React.useState<string | null>(null);
	const [busy, setBusy] = React.useState(false);
	const [hostingChoice, setHostingChoice] = React.useState<HostingChoice | null>(null);

	React.useEffect(() => {
		let active = true;

		invoke<ServerTunnelInfo>('get_server_tunnel', { directory })
			.then((info) => {
				if (!active) return;
				setEnabledState(info.enabled);
				setStatus(info.status);
				setAddress(info.address);
				setHostingChoice(info.hostingChoice ?? null);
			})
			.catch(() => {});

		return () => {
			active = false;
		};
	}, [directory]);

	React.useEffect(() => {
		let active = true;
		let unlisten: (() => void) | undefined;

		listen<PlayitTunnelStateEvent>('playit-tunnel-state', (event) => {
			if (event.payload.directory !== directory) return;
			setStatus(event.payload.status);
			if (event.payload.address) setAddress(event.payload.address);
			if (event.payload.status === 'online') setEnabledState(true);
			setError(event.payload.error);
			setMessage(event.payload.status === 'starting' ? (event.payload.message ?? null) : null);
		})
			.then((cleanup) => {
				if (!active) {
					cleanup();
					return;
				}
				unlisten = cleanup;
			})
			.catch(() => {});

		return () => {
			active = false;
			unlisten?.();
		};
	}, [directory]);

	const setEnabled = React.useCallback(
		async (next: boolean) => {
			setBusy(true);
			try {
				await invoke('set_server_tunnel', { directory, enabled: next });
				setEnabledState(next);
				setError(null);
				if (!next) {
					setStatus('offline');
				} else if (status === 'disabled') {
					setStatus('offline');
				}
				// The toggle can move the server's hosting choice (backend rule).
				void invoke<ServerTunnelInfo>('get_server_tunnel', { directory })
					.then((info) => setHostingChoice(info.hostingChoice ?? null))
					.catch(() => {});
				return true;
			} catch (err) {
				const message = getErrorMessage(err, 'Failed to update tunneling.');
				toast.error(message);
				return false;
			} finally {
				setBusy(false);
			}
		},
		[directory, status],
	);

	return { enabled, status, address, error, message, busy, hostingChoice, setEnabled };
}
