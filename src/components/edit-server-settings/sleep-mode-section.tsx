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
import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { useAutoSave } from '@/hooks/use-auto-save';
import { SettingsRow, SettingsRows } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SeamlessWakeRow } from './seamless-wake-row';

type SleepSettings = { sleep_enabled: boolean; sleep_idle_minutes: number; sleep_motd: string };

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

	const { id: serverId, directory } = server;
	const savedEnabled = server.sleep_enabled;
	const savedIdleMinutes = server.sleep_idle_minutes;
	const savedMotd = server.sleep_motd;
	const isSleeping = server.status === 'sleeping';
	// What our last save wrote: when the saved values become that, the fields
	// already show it (or something typed since, which saves next).
	const lastSentRef = React.useRef<SleepSettings | null>(null);

	// Follow the saved values when they change underneath (a sync from disk).
	// A field that already reads as the saved value keeps its text.
	React.useEffect(() => {
		const sent = lastSentRef.current;
		if (
			sent &&
			sent.sleep_enabled === savedEnabled &&
			sent.sleep_idle_minutes === savedIdleMinutes &&
			sent.sleep_motd === savedMotd
		) {
			// Our own save landing, once: a later change to the same values is followed.
			lastSentRef.current = null;
			return;
		}
		setEnabled(savedEnabled);
		setIdleMinutes(savedIdleMinutes);
		setMotd((current) => (storedSleepMotd(current) === savedMotd ? current : getEditableLiteralMotdValue(savedMotd)));
	}, [savedEnabled, savedIdleMinutes, savedMotd]);

	const next: SleepSettings = {
		sleep_enabled: enabled,
		sleep_idle_minutes: Math.max(1, idleMinutes),
		sleep_motd: storedSleepMotd(motd),
	};
	const isDirty =
		next.sleep_enabled !== savedEnabled ||
		next.sleep_idle_minutes !== savedIdleMinutes ||
		next.sleep_motd !== savedMotd;

	const save = async () => {
		lastSentRef.current = next;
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
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not save the sleep settings.'));
			throw err;
		}
	};

	const { status, flush, retry } = useAutoSave({
		changeKey: `${next.sleep_enabled}|${next.sleep_idle_minutes}|${next.sleep_motd}`,
		isDirty,
		enabled: !isBusy,
		save,
		onAbandoned: (err) =>
			toast.error(`The sleep settings were not saved. ${getErrorMessage(err, 'The change could not be saved.')}`),
	});

	return (
		<>
			<AutoSaveIndicator status={status} onRetry={() => void retry()} />
			{isSleeping && (
				<p className='mb-6 text-sm text-muted-foreground'>
					The server is asleep: changes apply the next time it sleeps.
				</p>
			)}
			<SettingsRows
				aria-disabled={isBusy}
				onBlur={flush}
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

				<SeamlessWakeRow server={server} disabled={isBusy} />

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
		</>
	);
};
