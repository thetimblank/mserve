import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebview } from '@tauri-apps/api/webview';
import type { PhysicalPosition } from '@tauri-apps/api/dpi';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { toast } from 'sonner';
import { getErrorMessage } from '@/lib/utils';
import type { ItemType, ReplacePrompt, UploadPreview } from './types';

const getFileName = (path: string) => path.split(/[/\\]/).filter(Boolean).pop() ?? path;

type Args = {
	type: ItemType;
	serverDirectory: string;
	disabled?: boolean;
	/** The item (or `__upload__`) an action is running on; one runs at a time. */
	busyFile: string | null;
	setBusyFile: (file: string | null) => void;
	onChanged?: () => Promise<void> | void;
};

/** Uploads picked or dropped files, asking first when a world would be replaced. */
export const useServerItemUpload = ({
	type,
	serverDirectory,
	disabled,
	busyFile,
	setBusyFile,
	onChanged,
}: Args) => {
	const [isDragging, setIsDragging] = React.useState(false);
	const [replacePrompt, setReplacePrompt] = React.useState<ReplacePrompt | null>(null);
	const dropZoneRef = React.useRef<HTMLButtonElement | null>(null);
	const disabledRef = React.useRef(disabled);
	const busyFileRef = React.useRef<string | null>(busyFile);

	React.useEffect(() => {
		disabledRef.current = disabled;
	}, [disabled]);

	React.useEffect(() => {
		busyFileRef.current = busyFile;
	}, [busyFile]);

	const confirmReplace = React.useCallback(
		(sourcePath: string, preview: UploadPreview) =>
			new Promise<boolean>((resolve) => {
				setReplacePrompt({ ...preview, sourceName: getFileName(sourcePath), resolve });
			}),
		[],
	);

	const settleReplacePrompt = (confirmed: boolean) => {
		replacePrompt?.resolve(confirmed);
		setReplacePrompt(null);
	};

	// Content is locked while the server runs: drop an open replace question.
	React.useEffect(() => {
		if (!disabled || !replacePrompt) return;
		replacePrompt.resolve(false);
		setReplacePrompt(null);
	}, [disabled, replacePrompt]);

	const uploadPath = React.useCallback(
		async (sourcePath: string) => {
			const payload = {
				directory: serverDirectory,
				itemType: type,
				sourcePath,
			};
			// A world upload can replace worlds other than the one it is named
			// after (a split zip's `world/`), so ask before replacing any.
			if (type === 'world') {
				const preview = await invoke<UploadPreview>('preview_server_item_upload', { payload });
				if (preview.replaces.length > 0 && !(await confirmReplace(sourcePath, preview))) return;
				// The server may have started while the question was open.
				if (disabledRef.current) {
					throw new Error('The server is running, so nothing was replaced. Stop it and upload again.');
				}
			}
			await invoke('upload_server_item', { payload });
		},
		[confirmReplace, serverDirectory, type],
	);

	// Tauri reports the drag position in physical pixels; the rect is in CSS pixels.
	const isInDropZone = React.useCallback((position: PhysicalPosition) => {
		const element = dropZoneRef.current;
		if (!element) return false;
		const { x, y } = position.toLogical(window.devicePixelRatio || 1);
		const rect = element.getBoundingClientRect();
		return x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom;
	}, []);

	const handleDroppedPaths = React.useCallback(
		async (paths: string[]) => {
			if (disabledRef.current || busyFileRef.current) return;

			const droppedPaths = paths.filter(
				(path): path is string => typeof path === 'string' && path.length > 0,
			);

			if (droppedPaths.length === 0) {
				toast.error('Could not read dropped file paths. Click the upload box to browse instead.');
				return;
			}

			busyFileRef.current = '__upload__';
			setBusyFile('__upload__');
			try {
				for (const path of droppedPaths) {
					await uploadPath(path);
				}
				await onChanged?.();
			} catch (err) {
				const message = getErrorMessage(err, 'Failed to upload dropped item.');
				toast.error(message);
			} finally {
				busyFileRef.current = null;
				setBusyFile(null);
			}
		},
		[onChanged, setBusyFile, uploadPath],
	);

	React.useEffect(() => {
		let unlisten: (() => void) | undefined;
		let disposed = false;

		void getCurrentWebview()
			.onDragDropEvent((event) => {
				const payload = event.payload;

				if (payload.type === 'over') {
					setIsDragging(isInDropZone(payload.position));
					return;
				}

				if (payload.type === 'drop') {
					setIsDragging(false);
					if (!isInDropZone(payload.position)) {
						return;
					}
					void handleDroppedPaths(payload.paths);
					return;
				}

				setIsDragging(false);
			})
			.then((unlistenFn) => {
				if (disposed) {
					unlistenFn();
					return;
				}
				unlisten = unlistenFn;
			})
			.catch(() => {
				setIsDragging(false);
			});

		return () => {
			disposed = true;
			setIsDragging(false);
			unlisten?.();
		};
	}, [handleDroppedPaths, isInDropZone]);

	const handleAddItem = async () => {
		if (disabled || busyFile) return;
		setBusyFile('__upload__');
		try {
			const selected = await openDialog({
				multiple: true,
				directory: false,
				title:
					type === 'plugin'
						? 'Add plugin(s)'
						: type === 'mod'
							? 'Add mod(s)'
							: type === 'world'
								? 'Add world zip/folder'
								: 'Add datapack(s)',
			});

			const paths = (Array.isArray(selected) ? selected : selected ? [selected] : []).filter(
				(path): path is string => typeof path === 'string',
			);

			for (const path of paths) {
				await uploadPath(path);
			}
			if (paths.length > 0) {
				await onChanged?.();
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to upload item.');
			toast.error(message);
		} finally {
			setBusyFile(null);
		}
	};

	return { isDragging, dropZoneRef, replacePrompt, settleReplacePrompt, handleAddItem };
};
