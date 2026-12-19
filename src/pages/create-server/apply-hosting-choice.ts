import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import type { HostingChoice } from '@/lib/hosting-choice';
import { getErrorMessage } from '@/lib/utils';

type ApplyHostingChoiceArgs = {
	directory: string;
	choice: HostingChoice | null;
	/** Port forwarding: turn on UPnP router forwarding (the slide's checkbox). */
	upnpAutoForward: boolean;
};

/** The backend's error as a clause to embed in a sentence (no trailing period). */
const describeError = (err: unknown) => getErrorMessage(err, 'unknown error').replace(/[.\s]+$/, '');

/**
 * Applies the connect slide's pick to a server that was just created (the choice
 * itself is already in its mserve.json): UPnP for port forwarding when the
 * checkbox is on, and the tunnel when a playit.gg account is linked. Without an
 * account, the server page prompts to link one. Never throws: the server exists
 * already, so a failure here is a toast, not a failed create.
 */
export const applyHostingChoice = async ({ directory, choice, upnpAutoForward }: ApplyHostingChoiceArgs) => {
	if (choice === 'port-forward' && upnpAutoForward) {
		try {
			await invoke('set_server_upnp', { directory, enabled: true });
		} catch (err) {
			toast.error(
				`Server created, but UPnP router forwarding couldn't be turned on: ${describeError(err)}. Try again in the server's settings.`,
			);
		}
		return;
	}

	if (choice === 'tunnel') {
		let claimed = false;
		try {
			claimed = (await invoke<{ claimed: boolean }>('get_playit_status')).claimed === true;
		} catch {
			claimed = false;
		}
		if (!claimed) return;
		try {
			await invoke('set_server_tunnel', { directory, enabled: true });
		} catch (err) {
			toast.error(
				`Server created, but the tunnel couldn't be turned on: ${describeError(err)}. Try again in the server's settings.`,
			);
		}
	}
};
