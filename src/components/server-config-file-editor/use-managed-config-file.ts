import React from 'react';
import { toast } from 'sonner';

import { getErrorMessage } from '@/lib/utils';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { useAutoSave } from '@/hooks/use-auto-save';

import { readManagedConfigFile, writeManagedConfigFile } from './file-operations';
import type { ServerConfigFileEditorProps } from './types';

/** What `buildContent` returns: the text, or the text with the state it was built from. */
type BuiltContent = string | { content: string; snapshot: unknown };

type UseManagedConfigFileOptions = ServerConfigFileEditorProps & {
	/**
	 * Loads file content into the editor's state: the file as read (`load`), or
	 * as it is after a save (`save`), when nothing was edited while it ran. Throw
	 * to report unreadable content.
	 */
	applyContent: (content: string, reason: 'load' | 'save') => void;
	/**
	 * The text to write. Throw (or reject) to report an invalid edit instead of
	 * saving. It may be async, e.g. to look up data the file needs; one that
	 * changes the editor's state on the way returns that new state as `snapshot`.
	 */
	buildContent: () => BuiltContent | Promise<BuiltContent>;
	isDirty: boolean;
	/** The editor's state: a new identity for every edit. */
	snapshot: unknown;
	/** Typed changes save only on `flush` (when a row loses focus), never after a pause. */
	saveOnFlushOnly?: boolean;
};

/**
 * The file plumbing shared by every config-file editor: load on mount, reload,
 * and save each change through the backend as it is made (staged while the
 * server runs). Each editor only owns its parsed state, and calls `flush` when
 * a field loses focus.
 */
export const useManagedConfigFile = ({
	serverDirectory,
	definition,
	disabled,
	onSaved,
	applyContent,
	buildContent,
	isDirty,
	snapshot,
	saveOnFlushOnly = false,
}: UseManagedConfigFileOptions) => {
	const [isLoading, setIsLoading] = React.useState(true);
	const [error, setError] = React.useState<string | null>(null);
	// Edited while a save ran: the editor kept its state, which still has to be
	// written even if it now matches what was loaded before that save.
	const [needsResave, setNeedsResave] = React.useState(false);
	const { isFilePending } = usePendingSettings();

	// Latest callbacks, so editors don't have to memoize them to avoid reloads.
	const callbacksRef = React.useRef({ applyContent, buildContent, onSaved });
	callbacksRef.current = { applyContent, buildContent, onSaved };
	const snapshotRef = React.useRef(snapshot);
	snapshotRef.current = snapshot;

	// The file's text the editor's state came from, so the backend can tell the
	// user's edits from what changed on disk since.
	const loadedContentRef = React.useRef<string | null>(null);

	// Saving doesn't lock the fields: that would take the focus from the one being typed in.
	const isLocked = Boolean(disabled || isLoading);
	const { fileName, title } = definition;

	const reload = React.useCallback(async () => {
		if (!serverDirectory.trim()) return;

		setIsLoading(true);
		setError(null);
		try {
			const result = await readManagedConfigFile(serverDirectory, fileName);
			loadedContentRef.current = result.content;
			setNeedsResave(false);
			callbacksRef.current.applyContent(result.content, 'load');
		} catch (err) {
			setError(getErrorMessage(err, `Could not load ${fileName}.`));
		} finally {
			setIsLoading(false);
		}
	}, [fileName, serverDirectory]);

	React.useEffect(() => {
		void reload();
	}, [reload]);

	const save = React.useCallback(async () => {
		setError(null);
		let content: string;
		let sentSnapshot: unknown;
		try {
			const built = await callbacksRef.current.buildContent();
			content = typeof built === 'string' ? built : built.content;
			sentSnapshot = typeof built === 'string' ? snapshotRef.current : built.snapshot;
		} catch (err) {
			// An invalid edit: held, with the reason under the editor.
			setError(getErrorMessage(err, `Could not save ${fileName}.`));
			throw err;
		}

		try {
			const result = await writeManagedConfigFile(serverDirectory, fileName, content, loadedContentRef.current);
			if (Object.is(snapshotRef.current, sentSnapshot)) {
				loadedContentRef.current = result.content;
				setNeedsResave(false);
				callbacksRef.current.applyContent(result.content, 'save');
			} else {
				// The editor keeps its state, which doesn't have what the result
				// picked up from disk.
				loadedContentRef.current = content;
				setNeedsResave(true);
			}
			if (result.warning) toast.warning(result.warning);
			await callbacksRef.current.onSaved?.();
		} catch (err) {
			const message = getErrorMessage(err, `Could not save ${fileName}.`);
			setError(message);
			toast.error(message);
			throw err;
		}
	}, [fileName, serverDirectory]);

	const { status, flush, retry } = useAutoSave({
		changeKey: snapshot,
		isDirty: isDirty || needsResave,
		enabled: !isLocked,
		delayMs: saveOnFlushOnly ? null : undefined,
		save,
		onAbandoned: (err) =>
			toast.error(`${title} was not saved. ${getErrorMessage(err, 'The change could not be saved.')}`),
	});

	/** The file has changes staged for the next start. */
	const isPending = isFilePending(fileName);

	return { isLoading, isLocked, isPending, error, setError, reload, flush, retry, status };
};
