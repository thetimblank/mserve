import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { ArrowUpCircle, CircleCheck, Download, Loader, RefreshCcw, TriangleAlert } from 'lucide-react';
import { toast } from 'sonner';
import { type Server, useServers } from '@/data/servers';
import { useServerUpdates } from '@/data/server-updates';
import { Button } from '@/components/ui/button';
import { SettingsRow } from '@/components/settings/settings-row';
import {
	AlertDialog,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { downloadAndResolveJarRow } from '@/lib/jar-download-service';
import { createProvider } from '@/lib/server-provider';
import { getServerNameFromDirectory } from '@/lib/mserve-server-mapper';
import { getStoredVersionLabel, type ServerUpdateTarget } from '@/lib/server-update-service';
import {
	buildSettingsFormFromServer,
	buildUpdateServerSettingsPayload,
	resolveNewDirectory,
} from '@/pages/server/server-utils';
import type {
	ServerSettingsForm,
	UpdateServerSettingsPayload,
	UpdateServerSettingsResult,
} from '@/pages/server/server-types';
import { getErrorMessage } from '@/lib/utils';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { isJvmRunningStatus, PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';

type Props = {
	server: Server;
	/**
	 * The settings the update saves along with the jar: the saved ones with the
	 * pending ones in place, so an update staged while the server runs keeps them.
	 */
	baseForm?: ServerSettingsForm;
	/** True while the surrounding settings form is locked (busy or saving). */
	disabled: boolean;
};

const buildUpdatePayload = (
	server: Server,
	baseForm: ServerSettingsForm,
	target: ServerUpdateTarget,
	downloadedJarPath: string,
): UpdateServerSettingsPayload => {
	// Keep the existing jar filename — only the contents + provider metadata change.
	const form: ServerSettingsForm = {
		...baseForm,
		provider: createProvider(target.provider, { file: server.file }),
		jar_swap_path: downloadedJarPath,
	};

	const payload = buildUpdateServerSettingsPayload(server.directory, form);
	payload.new_directory = resolveNewDirectory(payload, server.directory);
	return payload;
};

const ServerJarUpdateSection: React.FC<Props> = ({ server, baseForm, disabled }) => {
	const { updateServer } = useServers();
	const { getEntry, checkServer } = useServerUpdates();
	const { refresh: refreshPending } = usePendingSettings();
	const [isUpdating, setIsUpdating] = React.useState(false);
	const [confirmTarget, setConfirmTarget] = React.useState<ServerUpdateTarget | null>(null);

	const entry = getEntry(server.id);
	const isJvmRunning = isJvmRunningStatus(server.status);
	const isChecking = entry.status === 'checking';
	const actionsDisabled = disabled || isUpdating;

	const handleCheck = React.useCallback(() => {
		void checkServer(server);
	}, [checkServer, server]);

	const runUpdate = React.useCallback(
		async (target: ServerUpdateTarget, options: { backup: boolean }) => {
			setConfirmTarget(null);
			setIsUpdating(true);
			try {
				// The backup has to finish (and succeed) before the jar is swapped.
				if (options.backup) {
					await toast
						.promise(invoke('create_server_backup', { directory: server.directory }), {
							loading: 'Creating backup before updating...',
							success: 'Backup created.',
							error: (err) => getErrorMessage(err, 'Failed to create backup.'),
						})
						.unwrap();
				}

				const updatePromise = (async () => {
					const { result } = await downloadAndResolveJarRow(target.row);
					const payload = buildUpdatePayload(
						server,
						baseForm ?? buildSettingsFormFromServer(server),
						target,
						result.path,
					);
					const settingsResult = await invoke<UpdateServerSettingsResult>('update_server_settings', {
						payload,
					});
					return settingsResult;
				})();

				toast.promise(updatePromise, {
					loading: 'Downloading and installing the new jar...',
					success: (result) => (result.staged ? PENDING_SAVE_MESSAGE : 'Server jar updated.'),
					error: (err) => getErrorMessage(err, 'Failed to update server jar.'),
				});

				const settingsResult = await updatePromise;
				await refreshPending();
				if (settingsResult.staged) return;
				const updatedProvider = createProvider(settingsResult.provider, {
					file: settingsResult.file,
				});

				updateServer(server.id, {
					directory: settingsResult.directory,
					name: getServerNameFromDirectory(settingsResult.directory),
					file: settingsResult.file,
					provider: updatedProvider,
					telemetry_host: settingsResult.telemetryHost,
					telemetry_port: settingsResult.telemetryPort,
				});

				// Re-check against the freshly applied provider so the panel reflects
				// the up-to-date state immediately.
				void checkServer({ ...server, provider: updatedProvider });
			} catch {
				// Errors are surfaced via the toast.promise handlers above.
			} finally {
				setIsUpdating(false);
			}
		},
		[baseForm, checkServer, refreshPending, server, updateServer],
	);

	const handleUpdateClick = React.useCallback(() => {
		if (entry.status !== 'result' || entry.check.status !== 'update-available') return;
		const { check } = entry;
		if (check.status !== 'update-available') return;

		if (check.isMajorMcChange) {
			setConfirmTarget(check.target);
			return;
		}
		void runUpdate(check.target, { backup: false });
	}, [entry, runUpdate]);

	const { message, hasUpdate, latestLabel, isError } = React.useMemo(() => {
		switch (entry.status) {
			case 'checking':
				return {
					message: 'Checking for updates...',
					hasUpdate: false,
					latestLabel: null,
					isError: false,
				};
			case 'error':
				return { message: entry.error, hasUpdate: false, latestLabel: null, isError: true };
			case 'result': {
				const { check } = entry;
				if (check.status === 'unsupported') {
					return { message: check.reason, hasUpdate: false, latestLabel: null, isError: false };
				}
				if (check.status === 'up-to-date') {
					return {
						message: `Up to date.`,
						hasUpdate: false,
						latestLabel: null,
						isError: false,
					};
				}
				return {
					message: `Update available: ${check.currentLabel} → ${check.latestLabel}.${
						check.isMajorMcChange ? ' This crosses a major Minecraft version.' : ''
					}`,
					hasUpdate: true,
					latestLabel: check.latestLabel,
					isError: false,
				};
			}
			default:
				return { message: 'Not checked yet.', hasUpdate: false, latestLabel: null, isError: false };
		}
	}, [entry]);

	return (
		<SettingsRow
			title='Updates'
			titleAddon={
				hasUpdate && (
					<span className='rounded-full bg-accent px-2 py-0.5 text-xs font-medium text-accent-foreground'>
						Update available
					</span>
				)
			}
			description='Check the provider for a newer build and install it. The new jar is swapped in over the existing one.'>
			<div>
				<p className='font-medium'>{isChecking ? 'Checking' : (getStoredVersionLabel(server.provider) ?? '–')}</p>
				<p className={`text-sm ${isError ? 'text-destructive' : 'text-muted-foreground'}`}>{message}</p>
			</div>

			<div className='flex flex-wrap items-center gap-3'>
				<Button variant='secondary' onClick={handleCheck} disabled={isChecking || isUpdating}>
					<RefreshCcw className={isChecking ? 'animate-spin size-4' : 'size-4'} />
					{isChecking ? 'Checking...' : 'Check for Updates'}
				</Button>
				<Button onClick={handleUpdateClick} disabled={!hasUpdate || actionsDisabled}>
					{isUpdating ? <Loader className='animate-spin size-4' /> : <Download className='size-4' />}
					{isUpdating ? 'Updating...' : latestLabel ? `Update to ${latestLabel}` : 'Update'}
				</Button>
			</div>

			{hasUpdate && isJvmRunning && (
				<p className='text-sm text-muted-foreground'>
					The server is running, so the update is installed on its next start.
				</p>
			)}

			<AlertDialog open={confirmTarget !== null} onOpenChange={(open) => !open && setConfirmTarget(null)}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle className='flex items-center gap-2'>
							<TriangleAlert className='size-5 text-yellow-600 dark:text-yellow-400' />
							Major Minecraft version change
						</AlertDialogTitle>
						<AlertDialogDescription>
							This update changes the server to a new major Minecraft version
							{entry.status === 'result' && entry.check.status === 'update-available'
								? ` (${entry.check.currentLabel} → ${entry.check.latestLabel})`
								: ''}
							. Major version changes can have unwanted effects, including world data loss or
							corruption and incompatible plugins. We strongly recommend backing up first.
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>Cancel</AlertDialogCancel>
						<Button
							variant='secondary'
							onClick={() => confirmTarget && void runUpdate(confirmTarget, { backup: false })}>
							<ArrowUpCircle className='size-4' />
							Proceed
						</Button>
						<Button onClick={() => confirmTarget && void runUpdate(confirmTarget, { backup: true })}>
							<CircleCheck className='size-4' />
							Backup &amp; Proceed
						</Button>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>
		</SettingsRow>
	);
};

export default ServerJarUpdateSection;
