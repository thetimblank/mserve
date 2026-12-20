import React from 'react';
import { listen } from '@tauri-apps/api/event';
import {
	TOYBOX_TIMER_STATE_EVENT,
	getServerToyboxSchedules,
	getToyboxCountdowns,
	setServerToyboxSchedules,
	type ServerToyboxSchedules,
	type ServerToyboxSchedulesPatch,
	type ToyboxCountdown,
	type ToyboxTimerStateEvent,
} from '@/lib/toybox/schedules';
import { getErrorMessage } from '@/lib/utils';

const EMPTY: ServerToyboxSchedules = { announcements: [], timers: [], schedules: [], customButtons: [], unsupported: 0 };

/**
 * The server's announcements, timers, schedules and custom buttons, read once per directory
 * (`data` is `null` while loading). `save` writes the lists a patch sets and
 * keeps them as sent, so an editor opened again shows what was typed.
 */
export const useToyboxSchedules = (directory: string) => {
	const [data, setData] = React.useState<ServerToyboxSchedules | null>(null);
	const [error, setError] = React.useState<string | null>(null);

	React.useEffect(() => {
		let active = true;
		setData(null);
		setError(null);
		getServerToyboxSchedules(directory).then(
			(loaded) => {
				if (active) setData({ ...EMPTY, ...loaded });
			},
			(err) => {
				if (active) setError(getErrorMessage(err, 'Could not read the timers and schedules.'));
			},
		);
		return () => {
			active = false;
		};
	}, [directory]);

	const save = React.useCallback(
		async (patch: ServerToyboxSchedulesPatch) => {
			const saved = await setServerToyboxSchedules(directory, patch);
			setData((current) => ({
				...EMPTY,
				...current,
				...(patch as Partial<ServerToyboxSchedules>),
				unsupported: saved?.unsupported ?? current?.unsupported ?? 0,
			}));
		},
		[directory],
	);

	return { data, error, save };
};

/**
 * The countdowns running on the server, kept current by `toybox-timer-state`.
 * Empty while the server isn't online (a countdown ends with the run).
 */
export const useToyboxCountdowns = (directory: string, online: boolean) => {
	const [countdowns, setCountdowns] = React.useState<ToyboxCountdown[]>([]);

	React.useEffect(() => {
		setCountdowns([]);
		if (!online) return;
		let active = true;
		const unlisten = listen<ToyboxTimerStateEvent>(TOYBOX_TIMER_STATE_EVENT, (event) => {
			if (active && event.payload.directory === directory) setCountdowns(event.payload.countdowns);
		});
		getToyboxCountdowns(directory).then(
			(list) => {
				if (active && Array.isArray(list)) setCountdowns(list);
			},
			() => {},
		);
		return () => {
			active = false;
			void unlisten.then((stop) => stop());
		};
	}, [directory, online]);

	return { countdowns, setCountdowns };
};

/** Re-renders every second while `enabled`, returning the time of the last tick. */
export const useNow = (enabled: boolean) => {
	const [now, setNow] = React.useState(() => Date.now());
	React.useEffect(() => {
		if (!enabled) return;
		setNow(Date.now());
		const timer = window.setInterval(() => setNow(Date.now()), 1000);
		return () => window.clearInterval(timer);
	}, [enabled]);
	return now;
};
