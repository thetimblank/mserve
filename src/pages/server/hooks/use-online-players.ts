import type { OnlinePlayers } from '@/lib/player-actions';
import { usePolledInvoke, type PolledInvoke } from './use-polled-invoke';

// A safety net: joins and leaves already trigger a refresh through the live
// player count, this catches op/whitelist changes made elsewhere.
const POLL_INTERVAL_MS = 15000;

type Args = {
	directory: string;
	/** Off while the server isn't online (or is a proxy): nothing is polled. */
	enabled: boolean;
	/** The live player count from telemetry; a change triggers a refresh. */
	playersOnline: number | null;
};

/** The online players of one server over RCON, kept fresh while `enabled`. */
export const useOnlinePlayers = ({ directory, enabled, playersOnline }: Args): PolledInvoke<OnlinePlayers> =>
	usePolledInvoke<OnlinePlayers>({
		command: 'get_online_players',
		args: { directory },
		enabled,
		intervalMs: POLL_INTERVAL_MS,
		refreshKey: playersOnline,
		failure: 'Could not read the player list.',
	});
