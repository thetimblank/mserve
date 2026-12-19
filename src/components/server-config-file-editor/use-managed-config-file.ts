import React from 'react';
import { toast } from 'sonner';

import { getErrorMessage } from '@/lib/utils';
import { PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';

import { getManagedConfigToastId, readManagedConfigFile, writeManagedConfigFile } from './file-operations';
import type { ServerConfigFileEditorProps } from './types';
import { useUnsavedChangesToast } from './use-unsaved-changes-toast';

type UseManagedConfigFileOptions = ServerConfigFileEditorProps & {
	/** Loads file content into the editor's state. Throw to report unreadable content. */
	applyContent: (content: string) => void;
	/**
	 * The text to write. Throw (or reject) to report a validation error instead of
	 * saving. It may be async, e.g. to look up data the file needs.
	 */
	buildContent: () => string | Promise<string>;
	isDirty: boolean;
	/** Puts the editor's state back to what was last loaded. */
	resetValues: () => void;
};

/**
 * The file plumbing shared by every config-file editor: load on mount, reload,
 * save through the backend, reset, and the sticky "unsaved changes" toast.
 * Each editor only owns its parsed state.
 */
export const useManagedConfigFile = ({
	serverDirectory,
	definition,
	disabled,
	onSaved,
	applyContent,
	buildContent,
	isDirty,
	resetValues,
}: UseManagedConfigFileOptions) => {
	const [isLoading, setIsLoading] = React.useState(true);
	const [isSaving, setIsSaving] = React.useState(false);
	const [error, setError] = React.useState<string | null>(null);
	const { isFilePending } = usePendingSettings();

	// Latest callbacks, so editors don't have to memoize them to avoid reloads.
	const callbacksRef = React.useRef({ applyContent, buildContent, resetValues, onSaved });
	callbacksRef.current = { applyContent, buildContent, resetValues, onSaved };

	// The file's text as the editor last got it.
	const loadedContentRef = React.useRef<string | null>(null);
	const loadContent = React.useCallback((content: string) => {
		loadedContentRef.current = content;
		callbacksRef.current.applyContent(content);
	}, []);

	const isLocked = Boolean(disabled || isLoading || isSaving);
	const { fileName, title } = definition;
	const toastId = React.useMemo(
		() => getManagedConfigToastId(serverDirectory, fileName),
		[fileName, serverDirectory],
	);

	const reload = React.useCallback(async () => {
		if (!serverDirectory.trim()) return;

		setIsLoading(true);
		setError(null);
		try {
			const result = await readManagedConfigFile(serverDirectory, fileName);
			loadContent(result.content);
		} catch (err) {
			setError(getErrorMessage(err, `Could not load ${fileName}.`));
		} finally {
			setIsLoading(false);
		}
	}, [fileName, loadContent, serverDirectory]);

	React.useEffect(() => {
		void reload();
	}, [reload]);

	const reset = React.useCallback(() => {
		callbacksRef.current.resetValues();
		setError(null);
	}, []);

	const save = React.useCallback(async () => {
		if (isLocked) return;

		setError(null);
		setIsSaving(true);
		try {
			const content = await callbacksRef.current.buildContent();
			const result = await writeManagedConfigFile(serverDirectory, fileName, content, loadedContentRef.current);
			loadContent(result.content);
			if (result.warning) {
				toast.warning(result.warning);
			} else {
				toast.success(result.staged ? PENDING_SAVE_MESSAGE : `${title} saved.`);
			}
			await callbacksRef.current.onSaved?.();
		} catch (err) {
			const message = getErrorMessage(err, `Could not save ${fileName}.`);
			setError(message);
			// The inline error is out of sight when the server started just before the
			// save: the backend refuses it and the editor is now locked.
			toast.error(message);
		} finally {
			setIsSaving(false);
		}
	}, [fileName, isLocked, loadContent, serverDirectory, title]);

	useUnsavedChangesToast({ toastId, isDirty, isLocked, isSaving, onReset: reset, onSave: save });

	/** The file has changes staged for the next start. */
	const isPending = isFilePending(fileName);

	return { isLoading, isLocked, isPending, error, setError, reload, reset, save };
};
