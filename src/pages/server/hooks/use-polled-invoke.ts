import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getErrorMessage } from '@/lib/utils';

type Args = {
	/** The backend command to call. */
	command: string;
	/** Its arguments. A change (by value) drops the old result and reads again. */
	args: Record<string, unknown>;
	/** Off: nothing is called, and the last result is dropped. */
	enabled: boolean;
	intervalMs: number;
	/** A change reads again at once (the live player count, for example). */
	refreshKey?: unknown;
	/** The error shown when the backend's error has no message. */
	failure: string;
};

export type PolledInvoke<T> = {
	data: T | null;
	error: string | null;
	refresh: () => void;
};

/**
 * Calls a read-only backend command while `enabled`: at once, every
 * `intervalMs`, on `refresh()` and when `refreshKey` changes. Never two calls
 * at once (a refresh during one runs right after it), and a reply for
 * arguments the caller has since left is dropped.
 */
export const usePolledInvoke = <T>({
	command,
	args,
	enabled,
	intervalMs,
	refreshKey,
	failure,
}: Args): PolledInvoke<T> => {
	const argsKey = JSON.stringify(args);
	const [data, setData] = React.useState<T | null>(null);
	const [error, setError] = React.useState<string | null>(null);
	const inFlight = React.useRef(false);
	const queued = React.useRef(false);
	const activeRef = React.useRef(enabled);
	activeRef.current = enabled;
	const argsKeyRef = React.useRef(argsKey);
	argsKeyRef.current = argsKey;
	// A refresh asked for after the page left (the runner's delayed re-read) calls nothing.
	const mountedRef = React.useRef(false);
	React.useEffect(() => {
		mountedRef.current = true;
		return () => {
			mountedRef.current = false;
		};
	}, []);

	const refresh = React.useCallback(() => {
		if (!activeRef.current || !mountedRef.current) return;
		if (inFlight.current) {
			queued.current = true;
			return;
		}
		inFlight.current = true;
		const isCurrent = () => mountedRef.current && activeRef.current && argsKeyRef.current === argsKey;
		invoke<T>(command, JSON.parse(argsKey) as Record<string, unknown>)
			.then((result) => {
				if (!isCurrent()) return;
				setData(result);
				setError(null);
			})
			.catch((err) => {
				if (!isCurrent()) return;
				setError(getErrorMessage(err, failure));
			})
			.finally(() => {
				inFlight.current = false;
				if (queued.current) {
					queued.current = false;
					latestRefresh.current();
				}
			});
	}, [argsKey, command, failure]);
	// The queued re-run uses the newest `refresh`, so it reads the current arguments.
	const latestRefresh = React.useRef(refresh);
	latestRefresh.current = refresh;

	React.useEffect(() => {
		setData(null);
		setError(null);
	}, [argsKey, enabled]);

	React.useEffect(() => {
		if (!enabled) return;
		refresh();
		const intervalId = window.setInterval(refresh, intervalMs);
		return () => window.clearInterval(intervalId);
	}, [enabled, intervalMs, refresh, refreshKey]);

	return { data, error, refresh };
};
