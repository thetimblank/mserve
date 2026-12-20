/**
 * The Toybox pins of each server, keyed by directory and shared by the
 * Toybox tab and the Overview panels, so a pin made in one shows in the other
 * at once. Read once per server from `get_server_toybox`; every change is
 * saved with `set_server_toybox`, never two saves of one server at once (a
 * change made during a save is sent right after it).
 */
import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { getErrorMessage } from '@/lib/utils';
import { resolveToyboxPins, setToyboxPin } from './pins';

/** `get_server_toybox` / `set_server_toybox`: the `.mserve-toybox.json` data. */
export type ServerToybox = {
	/** `null` until the user changes a pin: the defaults apply. */
	pins: string[] | null;
};

/** A change for `set_server_toybox`: set fields replace the stored ones, the rest is kept. */
export type ServerToyboxPatch = Partial<{ pins: readonly string[] }>;

export const getServerToybox = (directory: string) => invoke<ServerToybox>('get_server_toybox', { directory });

export const setServerToybox = (directory: string, patch: ServerToyboxPatch) =>
	invoke<ServerToybox>('set_server_toybox', { directory, patch });

/** Loaded pins by directory. A directory not in the map is still loading. */
const pinsByDirectory = new Map<string, readonly string[]>();
const loads = new Map<string, Promise<void>>();
const saves = new Map<string, { dirty: boolean }>();
/** Why the last read of a server's pins failed. Cleared by the next read that works. */
const loadErrors = new Map<string, string>();
const listeners = new Set<() => void>();
/** Bumped by a reset, so a load still running from before it is dropped. */
let generation = 0;

const emit = () => {
	for (const listener of listeners) listener();
};

const setPins = (directory: string, pins: readonly string[]) => {
	pinsByDirectory.set(directory, pins);
	emit();
};

/**
 * Reads the server's pins once. A sidecar that can't be read (in use, no
 * permission) leaves them unloaded, so a pin toggle can't save the defaults
 * over the stored pins; the next mount of a reader tries again.
 */
export const loadToyboxPins = (directory: string): Promise<void> => {
	const running = loads.get(directory);
	if (running) return running;
	const started = generation;
	const load = getServerToybox(directory).then(
		(toybox) => {
			if (started !== generation) return;
			loadErrors.delete(directory);
			if (!pinsByDirectory.has(directory)) setPins(directory, resolveToyboxPins(toybox?.pins));
		},
		(err) => {
			if (started !== generation) return;
			loads.delete(directory);
			loadErrors.set(directory, getErrorMessage(err, 'Could not read the Toybox pins.'));
			emit();
		},
	);
	loads.set(directory, load);
	return load;
};

const save = async (directory: string) => {
	const running = saves.get(directory);
	if (running) {
		running.dirty = true;
		return;
	}
	const state = { dirty: false };
	saves.set(directory, state);
	try {
		do {
			state.dirty = false;
			const pins = pinsByDirectory.get(directory);
			if (!pins) return;
			await setServerToybox(directory, { pins });
		} while (state.dirty);
	} catch (err) {
		toast.error(getErrorMessage(err, 'Could not save the pins.'));
		// Show what is really stored.
		pinsByDirectory.delete(directory);
		loads.delete(directory);
		emit();
		void loadToyboxPins(directory);
	} finally {
		saves.delete(directory);
	}
};

/** The server's pins, or `null` while they load (or after a failed read). */
export const getToyboxPins = (directory: string): readonly string[] | null =>
	pinsByDirectory.get(directory) ?? null;

/** Why the server's pins couldn't be read, else `null`. */
export const getToyboxPinsError = (directory: string): string | null => loadErrors.get(directory) ?? null;

/** Pins or unpins one action and saves the change. Ignored until the pins have loaded. */
export const setToyboxActionPinned = (directory: string, id: string, pinned: boolean): void => {
	const current = pinsByDirectory.get(directory);
	if (!current) return;
	const next = setToyboxPin(current, id, pinned);
	if (next === current) return;
	setPins(directory, next);
	void save(directory);
};

/** Forgets every server's pins (tests). Mounted readers keep what they show. */
export const resetToyboxStore = (): void => {
	generation += 1;
	pinsByDirectory.clear();
	loads.clear();
	saves.clear();
	loadErrors.clear();
};

const subscribe = (listener: () => void) => {
	listeners.add(listener);
	return () => {
		listeners.delete(listener);
	};
};

/**
 * The server's pins (`null` until they have loaded), why they couldn't be
 * read (`error`), and a setter that saves. Pin toggles stay off while `pins`
 * is `null`.
 */
export const useToyboxPins = (directory: string) => {
	const pins = React.useSyncExternalStore(subscribe, () => getToyboxPins(directory));
	const error = React.useSyncExternalStore(subscribe, () => getToyboxPinsError(directory));

	React.useEffect(() => {
		void loadToyboxPins(directory);
	}, [directory, pins]);

	const setPinned = React.useCallback(
		(id: string, pinned: boolean) => setToyboxActionPinned(directory, id, pinned),
		[directory],
	);
	return { pins, error, setPinned };
};
