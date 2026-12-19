import React from 'react';
import { toast } from 'sonner';

import MotdEditor from '@/components/motd-editor';
import { ServerIconPicker } from '@/components/server-icon-picker';
import { useUnsavedChangesToast } from '@/components/server-config-file-editor/use-unsaved-changes-toast';
import { SettingsRow, SettingsRows } from '@/components/settings/settings-row';
import type { Server } from '@/data/servers';
import { useExperience } from '@/data/user';
import { BungeeConfigLayoutError } from '@/lib/bungee-config-yaml';
import { loadServerIcon, setServerIconFromPath } from '@/lib/server-icon';
import { cn, getErrorMessage } from '@/lib/utils';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { PENDING_SAVE_MESSAGE } from '@/lib/pending-settings';

import { type LoadedServerListMotd, resolveServerListMotdSource, type ServerListMotdSource } from './server-list-motd';

type Props = {
	server: Server;
	disabled: boolean;
	/** Called after the message's config file was written (it may not have existed before). */
	onPropertiesSaved?: () => Promise<void> | void;
};

const ICON_HINT = 'Click the icon to change it, or drop an image on it.';

/**
 * How the server looks in the multiplayer list: its MOTD and icon, edited in
 * one preview of the list entry. The message is saved to the server type's own
 * file (server.properties, velocity.toml or BungeeCord's config.yml); the icon
 * is the server-icon.png every type reads.
 */
export function ServerListSettingsSection({ server, disabled, onPropertiesSaved }: Props) {
	const { isAdvanced } = useExperience();
	const directory = server.directory;
	const source = resolveServerListMotdSource(server.provider.name);
	const [iconUrl, setIconUrl] = React.useState<string | null>(null);
	const [isIconBusy, setIsIconBusy] = React.useState(false);
	// null while loading, so a save can never write over a MOTD not read yet.
	const [loaded, setLoaded] = React.useState<LoadedServerListMotd | null>(null);
	const [motd, setMotd] = React.useState('');
	const [motdError, setMotdError] = React.useState<string | null>(null);
	const [isSaving, setIsSaving] = React.useState(false);
	const { isPropertyPending } = usePendingSettings();

	React.useEffect(() => {
		let cancelled = false;
		setLoaded(null);
		setMotdError(null);
		loadServerIcon(directory)
			.then((url) => !cancelled && setIconUrl(url))
			.catch(() => !cancelled && setIconUrl(null));
		source
			?.load(directory)
			.then((next) => {
				if (cancelled) return;
				setLoaded(next);
				setMotd(next.value);
			})
			.catch((err) => {
				if (cancelled) return;
				setMotdError(
					err instanceof BungeeConfigLayoutError
						? err.message
						: getErrorMessage(err, `Could not read ${source.fileName}.`) +
								' Fix the file, then reopen this page to edit the message.',
				);
			});
		return () => {
			cancelled = true;
		};
	}, [directory, source]);

	const handlePickIcon = React.useCallback(
		async (path: string) => {
			setIsIconBusy(true);
			try {
				await setServerIconFromPath(directory, path);
				setIconUrl(await loadServerIcon(directory));
				toast.success('Server icon saved. Players see it the next time the server starts.');
			} catch (err) {
				toast.error(getErrorMessage(err, 'Could not set the server icon.'));
			} finally {
				setIsIconBusy(false);
			}
		},
		[directory],
	);

	// A proxy writes its config on its first start; until then there is nothing to patch.
	const isMissingFile = loaded !== null && loaded.content === null && !source?.creatableBeforeFirstStart;
	const canEditMotd = !disabled && loaded !== null && !isMissingFile;
	const toastId = `server-list-motd-${directory}`;
	const isDirty = loaded !== null && motd !== loaded.value;

	const resetMotd = React.useCallback(() => setMotd(loaded?.value ?? ''), [loaded]);

	const saveMotd = React.useCallback(async () => {
		if (!source || !canEditMotd || loaded === null) return;
		setIsSaving(true);
		try {
			const saved = await source.save(directory, loaded, motd);
			setLoaded(saved);
			toast.success(saved.staged ? PENDING_SAVE_MESSAGE : 'Server list message saved.');
			await onPropertiesSaved?.();
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not save the server list message.'));
		} finally {
			setIsSaving(false);
		}
	}, [canEditMotd, directory, loaded, motd, onPropertiesSaved, source]);

	useUnsavedChangesToast({
		toastId,
		isDirty,
		isLocked: disabled,
		isSaving,
		onReset: resetMotd,
		onSave: saveMotd,
		saveLabel: 'Save message',
	});

	const iconPicker = (
		<ServerIconPicker
			iconUrl={iconUrl}
			onPickPath={(path) => void handlePickIcon(path)}
			disabled={disabled}
			busy={isIconBusy}
		/>
	);

	const rowsClassName = cn('transition-opacity', disabled && 'pointer-events-none opacity-50');

	if (!source) {
		return (
			<SettingsRows aria-disabled={disabled} className={rowsClassName}>
				<SettingsRow
					title='Server icon'
					description={`A proxy keeps its message in its own config file. ${ICON_HINT}`}
					control={iconPicker}
				/>
			</SettingsRows>
		);
	}

	const listenerCount = loaded?.listenerCount ?? 0;
	const notes = [
		isMissingFile &&
			`Start the proxy once so it creates ${source.fileName}, then edit its message here. The icon works already.`,
		listenerCount > 1 &&
			`This proxy has ${listenerCount} listeners in config.yml. Saving sets this message on all of them.`,
	].filter((note): note is string => Boolean(note));

	return (
		<SettingsRows aria-disabled={disabled} className={rowsClassName}>
			<div className='space-y-3'>
				<MotdEditor
					label='Message (MOTD)'
					labelAddon={
						<PendingBadge show={source.kind === 'server-properties' && isPropertyPending('motd')} />
					}
					description={describeMotd(source.kind)}
					title={server.name}
					icon={iconPicker}
					value={motd}
					onChange={setMotd}
					format={source.format}
					advancedMode={isAdvanced}
					disabled={!canEditMotd}
				/>
				{notes.map((note) => (
					<p key={note} className='text-sm text-muted-foreground'>
						{note}
					</p>
				))}
				{motdError && <p className='text-sm text-destructive'>{motdError}</p>}
			</div>
		</SettingsRows>
	);
}

const describeMotd = (kind: ServerListMotdSource['kind']) => {
	switch (kind) {
		case 'velocity-toml':
			return `The two lines players see under your proxy in their list, saved to velocity.toml in MiniMessage format. ${ICON_HINT}`;
		case 'bungee-config-yml':
			return `The two lines players see under your proxy in their list, saved to config.yml with & color codes. ${ICON_HINT}`;
		default:
			return `The two lines players see under your server in their list. ${ICON_HINT}`;
	}
};
