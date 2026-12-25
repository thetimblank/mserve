import React from 'react';
import {
	getToyboxGamerules,
	type GameruleReading,
	type ToyboxAction,
	type ToyboxLiveState,
} from '@/lib/toybox/actions';
import { usePolledInvoke } from '../hooks/use-polled-invoke';

// Game rules change only by command; the runner refreshes after each Toybox
// action, so this only catches changes made in game or in the console.
const POLL_INTERVAL_MS = 30000;

type Args = {
	directory: string;
	/** Off while the server isn't online: nothing is read. */
	enabled: boolean;
	/** The server's Minecraft version, passed on to the builders. */
	version: string | null;
	/** The actions shown; the game rules they read are asked for. */
	actions: readonly ToyboxAction[];
};

/**
 * What the shown Toybox actions read from the running server: its version and
 * their game rules (`get_gamerules`, over RCON). Nothing is called when none
 * of the actions reads a game rule. `refresh` reads the rules again; `error`
 * says why they couldn't be read (RCON off, for example). `rulesRead` is true
 * once the server answered, so a rule missing from `live` is one it didn't report.
 */
export const useToyboxLiveState = ({ directory, enabled, version, actions }: Args) => {
	const names = React.useMemo(() => getToyboxGamerules(actions).sort(), [actions]);
	const { data, error, refresh } = usePolledInvoke<Record<string, GameruleReading>>({
		command: 'get_gamerules',
		args: { directory, names },
		enabled: enabled && names.length > 0,
		intervalMs: POLL_INTERVAL_MS,
		failure: 'Could not read the game rules.',
	});
	const live = React.useMemo<ToyboxLiveState>(() => ({ version, gamerules: data ?? {} }), [data, version]);
	return { live, rulesRead: data !== null, error, refresh };
};
