import React from 'react';
import { useExperience } from '@/data/user';
import { Checkbox } from '@/components/ui/checkbox';
import { SLEEP_IDLE_PRESETS_MINUTES } from '@/lib/mserve-consts';
import { getEditableLiteralMotdValue, getStoredLiteralMotdValue } from '@/lib/motd-format';
import MotdEditor from '@/components/motd-editor';
import { DurationPicker } from '@/components/duration-picker';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell } from './section-shell';

export const SleepModeSettingsSection: React.FC = () => {
	const { settingsForm, updateSettingsField, isFormLocked } = useEditServerSettings();
	const { isAdvanced } = useExperience();
	const enabled = settingsForm.sleep_enabled;

	return (
		<SectionShell>
			<SettingsRow
				title='Sleep when no one is playing'
				htmlFor='edit-sleep-enabled'
				description='After the server sits empty for a while, mserve stops it to free up memory and holds its port. Players still see it in their server list, and it boots back up the moment someone tries to join. Sleep state is in-memory, so it resets if mserve is closed.'
				control={
					<Checkbox
						id='edit-sleep-enabled'
						checked={enabled}
						onCheckedChange={(checked) =>
							updateSettingsField('sleep_enabled', typeof checked === 'boolean' ? checked : false)
						}
					/>
				}
			/>

			<SettingsRow
				title={<span id='sleep-idle-label'>Idle time before sleeping</span>}
				description='How long the server stays empty before it goes to sleep.'>
				<DurationPicker
					aria-labelledby='sleep-idle-label'
					value={settingsForm.sleep_idle_minutes}
					presets={SLEEP_IDLE_PRESETS_MINUTES}
					min={1}
					disabled={!enabled || isFormLocked}
					onValueChange={(minutes) => updateSettingsField('sleep_idle_minutes', minutes)}
				/>
			</SettingsRow>

			<MotdEditor
				label='Sleeping server list message (MOTD)'
				description='Shown in the multiplayer list while the server is asleep.'
				value={getEditableLiteralMotdValue(settingsForm.sleep_motd)}
				onChange={(nextValue) =>
					updateSettingsField('sleep_motd', getStoredLiteralMotdValue(nextValue))
				}
				format='legacy'
				advancedMode={isAdvanced}
				disabled={!enabled || isFormLocked}
			/>
		</SectionShell>
	);
};
