import React from 'react';
import { useExperience } from '@/data/user';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { TELEMETRY_POLLING } from '@/lib/mserve-consts';
import { type TelemetryKey } from '@/lib/mserve-schema';
import type { Server } from '@/data/servers';
import { RconSettingRow } from '@/pages/server/rcon-setting-row';
import { PendingBadge } from '../pending-settings/pending-badge';
import { usePendingSettings } from '../pending-settings/pending-settings-context';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell } from './section-shell';

const TELEMETRY_LABELS: Record<TelemetryKey, string> = {
	list: 'Players list polling',
	tps: 'TPS polling',
	version: 'Version polling',
	online: 'Online status polling',
	ram: 'RAM metrics',
	cpu: 'CPU metrics',
	provider: 'Provider version telemetry',
};

/**
 * What mserve polls and how it reaches the server: the telemetry checkboxes, the
 * target host/port (Advanced), and the RCON toggle. Proxies have no RCON, so
 * `showRcon` is off for them.
 */
export const TelemetryRconSettingsSection: React.FC<{
	server: Server;
	disabled: boolean;
	showRcon: boolean;
}> = ({ server, disabled, showRcon }) => {
	const { settingsForm, updateSettingsField, toggleSupportedTelemetry, providerCommandSupport } =
		useEditServerSettings();
	const { isAdvanced } = useExperience();
	const { isMservePending, pendingProviderFields } = usePendingSettings();

	return (
		<SectionShell>
			<SettingsRow
				title='Supported telemetry'
				titleAddon={<PendingBadge show={pendingProviderFields.has('supported_telemetry')} />}
				description='Which telemetry checks mserve is allowed to run for this server provider.'>
				<div className='flex flex-col gap-3'>
					{TELEMETRY_POLLING.map((telemetryKey) => {
						const checked = settingsForm.provider.supported_telemetry.includes(telemetryKey);
						const disabled =
							(telemetryKey === 'tps' && !providerCommandSupport.supportsTpsCommand) ||
							(telemetryKey === 'version' && !providerCommandSupport.supportsVersionCommand);
						return (
							<Label key={telemetryKey} className='flex items-center gap-3'>
								<Checkbox
									checked={checked}
									disabled={disabled}
									onCheckedChange={(value) =>
										toggleSupportedTelemetry(telemetryKey, typeof value === 'boolean' ? value : false)
									}
								/>
								{TELEMETRY_LABELS[telemetryKey]}
							</Label>
						);
					})}
				</div>
			</SettingsRow>

			{showRcon && <RconSettingRow server={server} disabled={disabled} />}

			{isAdvanced && (
				<SettingsRow
					title='Telemetry target'
					titleAddon={
						<PendingBadge show={isMservePending('telemetry_host') || isMservePending('telemetry_port')} />
					}
					description='The address mserve polls for telemetry.'>
					<div className='grid gap-4 @md:grid-cols-[minmax(0,1fr)_10rem]'>
						<div className='space-y-2'>
							<Label htmlFor='edit-telemetry-host'>Telemetry host</Label>
							<Input
								id='edit-telemetry-host'
								placeholder='127.0.0.1'
								value={settingsForm.telemetry_host}
								onChange={(event) => updateSettingsField('telemetry_host', event.target.value)}
							/>
						</div>
						<div className='space-y-2'>
							<Label htmlFor='edit-telemetry-port'>Telemetry port</Label>
							<Input
								id='edit-telemetry-port'
								type='number'
								min={1}
								max={65535}
								placeholder='25565'
								value={settingsForm.telemetry_port}
								onChange={(event) => updateSettingsField('telemetry_port', Number(event.target.value))}
							/>
						</div>
					</div>
				</SettingsRow>
			)}
		</SectionShell>
	);
};
