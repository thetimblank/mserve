import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import { useServers } from '@/data/servers';
import { useExperience } from '@/data/user';
import { Checkbox } from '@/components/ui/checkbox';
import { DEFAULT_SLEEP_MOTD, SLEEP_IDLE_PRESETS_MINUTES } from '@/lib/mserve-consts';
import { getEditableLiteralMotdValue, getStoredLiteralMotdValue } from '@/lib/motd-format';
import { cn, getErrorMessage } from '@/lib/utils';
import MotdEditor from '@/components/motd-editor';
import { DurationPicker } from '@/components/duration-picker';
import { ServerIconTile } from '@/components/server-icon-tile';
import { useUnsavedChangesToast } from '@/components/server-config-file-editor/use-unsaved-changes-toast';
import { SettingsRow, SettingsRows } from '../settings/settings-row';
import { useEditServerSettings } from './context';

/** What the sleeping server shows when its MOTD is cleared (the backend does the same). */
const storedSleepMotd = (editorValue: string) => {
	const stored = getStoredLiteralMotdValue(editorValue);
	return stored.trim() ? stored : DEFAULT_SLEEP_MOTD;
};

/**
 * Sleep mode. Unlike the rest of the settings form, this section saves on its
 * own and stays editable while the server runs: the backend reads the idle time
 * from mserve.json on every poll and the sleeping MOTD and icon when sleep
 * starts. The idle time and MOTD do not depend on "Sleep when no one is
 * playing", since the Sleep button uses them too.
 */
export const SleepModeSettingsSection: React.FC = () => {
	const { server, updateSettingsField, isBusy } = useEditServerSettings();
	const { updateServer } = useServers();
	const { isAdvanced } = useExperience();

	const [enabled, setEnabled] = React.useState(server.sleep_enabled);
	const [idleMinutes, setIdleMinutes] = React.useState(server.sleep_idle_minutes);
	const [motd, setMotd] = React.useState(() => getEditableLiteralMotdValue(server.sleep_motd));
	const [isSaving, setIsSaving] = React.useState(false);

	const { id: serverId, directory } = server;
	const savedEnabled = server.sleep_enabled;
	const savedIdleMinutes = server.sleep_idle_minutes;
	const savedMotd = server.sleep_motd;
	const isSleeping = server.status === 'sleeping';

	// Follow the saved values when they change underneath (a sync from disk, or
	// our own save landing).
	React.useEffect(() => {
		setEnabled(savedEnabled);
		setIdleMinutes(savedIdleMinutes);
		setMotd(getEditableLiteralMotdValue(savedMotd));
	}, [savedEnabled, savedIdleMinutes, savedMotd]);

	const isDirty =
		enabled !== savedEnabled || idleMinutes !== savedIdleMinutes || storedSleepMotd(motd) !== savedMotd;

	const reset = React.useCallback(() => {
		setEnabled(savedEnabled);
		setIdleMinutes(savedIdleMinutes);
		setMotd(getEditableLiteralMotdValue(savedMotd));
	}, [savedEnabled, savedIdleMinutes, savedMotd]);

	const save = React.useCallback(async () => {
		if (isBusy) return;
		const next = {
			sleep_enabled: enabled,
			sleep_idle_minutes: Math.max(1, idleMinutes),
			sleep_motd: storedSleepMotd(motd),
		};
		setIsSaving(true);
		try {
			await invoke('set_server_sleep_settings', {
				directory,
				sleepEnabled: next.sleep_enabled,
				sleepIdleMinutes: next.sleep_idle_minutes,
				sleepMotd: next.sleep_motd,
			});
			updateServer(serverId, next);
			// Keep the page's form in step, so its own save never writes old sleep values back.
			updateSettingsField('sleep_enabled', next.sleep_enabled);
			updateSettingsField('sleep_idle_minutes', next.sleep_idle_minutes);
			updateSettingsField('sleep_motd', next.sleep_motd);
			toast.success(
				isSleeping
					? 'Sleep settings saved. They apply the next time the server sleeps.'
					: 'Sleep settings saved.',
			);
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not save the sleep settings.'));
		} finally {
			setIsSaving(false);
		}
	}, [directory, enabled, idleMinutes, isBusy, isSleeping, motd, serverId, updateServer, updateSettingsField]);

	useUnsavedChangesToast({
		toastId: `sleep-settings-${serverId}`,
		isDirty,
		isLocked: isBusy,
		isSaving,
		onReset: reset,
		onSave: save,
		saveLabel: 'Save sleep settings',
	});

	return (
		<SettingsRows
			aria-disabled={isBusy}
			className={cn('transition-opacity', isBusy && 'pointer-events-none opacity-50')}>
			<SettingsRow
				title='Sleep when no one is playing'
				htmlFor='edit-sleep-enabled'
				description='After the server sits empty for a while, mserve stops it to free up memory and holds its port. Players still see it in their server list, and it boots back up the moment someone tries to join. Sleep state is in-memory, so it resets if mserve is closed.'
				control={
					<Checkbox
						id='edit-sleep-enabled'
						checked={enabled}
						disabled={isBusy}
						onCheckedChange={(checked) => setEnabled(typeof checked === 'boolean' ? checked : false)}
					/>
				}
			/>

			<SettingsRow
				title={<span id='sleep-idle-label'>Idle time before sleeping</span>}
				description='How long the server stays empty before it goes to sleep.'>
				<DurationPicker
					aria-labelledby='sleep-idle-label'
					value={idleMinutes}
					presets={SLEEP_IDLE_PRESETS_MINUTES}
					min={1}
					disabled={isBusy}
					onValueChange={setIdleMinutes}
				/>
			</SettingsRow>

			<MotdEditor
				label='Sleeping server list message (MOTD)'
				description='Shown in the multiplayer list while the server is asleep, next to the server icon. Used whenever the server sleeps, automatically or when you press Sleep.'
				title={server.name}
				icon={<ServerIconTile directory={directory} disabled={isBusy} />}
				value={motd}
				onChange={setMotd}
				format='legacy'
				advancedMode={isAdvanced}
				disabled={isBusy}
			/>
		</SettingsRows>
	);
};
