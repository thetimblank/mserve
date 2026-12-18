import React from 'react';
import { useExperience } from '@/data/user';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { TELEMETRY_POLLING } from '@/lib/mserve-consts';
import { type TelemetryKey } from '@/lib/mserve-schema';
import {
	createProvider,
	getProviderDisplayName,
	isServerProvider,
	PROVIDER_NAMES,
} from '@/lib/server-provider';
import { parseJdkVersions } from '@/lib/java-compatibility';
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

export const ProviderTelemetrySettingsSection: React.FC = () => {
	const {
		server,
		settingsForm,
		updateProvider,
		updateSettingsField,
		toggleSupportedTelemetry,
		providerCommandSupport,
		jdkVersionsDraft,
		setJdkVersionsDraft,
	} = useEditServerSettings();
	const { isAdvanced } = useExperience();

	return (
		<SectionShell>
			{isAdvanced && (
				<SettingsRow
					title='Provider'
					description='Provider metadata controls telemetry and runtime compatibility hints.'>
					<div className='grid @md:grid-cols-2 gap-4 items-start'>
						<div className='space-y-2'>
							<Label htmlFor='edit-provider'>Provider name</Label>
							<Select
								value={settingsForm.provider.name}
								onValueChange={(value) => {
									if (!isServerProvider(value)) return;
									const base = createProvider(value);
									updateProvider((provider) => ({
										...base,
										file: provider.file || server.file || base.file,
										minecraft_version: provider.minecraft_version || base.minecraft_version,
										provider_version: provider.provider_version || base.provider_version,
										jdk_versions:
											provider.jdk_versions.length > 0 ? provider.jdk_versions : base.jdk_versions,
										supported_telemetry:
											provider.supported_telemetry.length > 0
												? provider.supported_telemetry
												: base.supported_telemetry,
										stable: provider.stable,
										download_url: provider.download_url,
									}));
								}}>
								<SelectTrigger id='edit-provider' className='w-full'>
									<SelectValue placeholder='Select provider' />
								</SelectTrigger>
								<SelectContent>
									{PROVIDER_NAMES.map((option) => (
										<SelectItem key={option} value={option}>
											{getProviderDisplayName(option)}
										</SelectItem>
									))}
								</SelectContent>
							</Select>
						</div>

						<div className='space-y-2'>
							<Label htmlFor='edit-provider-stable'>Stable release</Label>
							<Label className='flex items-center gap-3'>
								<Checkbox
									checked={settingsForm.provider.stable}
									onCheckedChange={(checked) =>
										updateProvider((provider) => ({
											...provider,
											stable: typeof checked === 'boolean' ? checked : false,
										}))
									}
								/>
								Stable
							</Label>
						</div>

						<div className='space-y-2'>
							<Label htmlFor='edit-provider-minecraft-version'>Minecraft version</Label>
							<Input
								id='edit-provider-minecraft-version'
								placeholder='1.21.11'
								value={settingsForm.provider.minecraft_version}
								onChange={(event) =>
									updateProvider((provider) => ({
										...provider,
										minecraft_version: event.target.value,
									}))
								}
							/>
						</div>

						<div className='space-y-2'>
							<Label htmlFor='edit-provider-provider-version'>Provider version</Label>
							<Input
								id='edit-provider-provider-version'
								placeholder='130'
								value={settingsForm.provider.provider_version}
								onChange={(event) =>
									updateProvider((provider) => ({
										...provider,
										provider_version: event.target.value,
									}))
								}
							/>
						</div>

						<div className='space-y-2'>
							<Label htmlFor='edit-provider-jdk-versions'>
								Supported JDK versions (comma separated)
							</Label>
							<Input
								id='edit-provider-jdk-versions'
								placeholder='17, 21'
								value={jdkVersionsDraft}
								onChange={(event) => {
									const next = event.target.value;
									setJdkVersionsDraft(next);
									updateProvider((provider) => ({
										...provider,
										jdk_versions: parseJdkVersions(next),
									}));
								}}
							/>
						</div>

						<div className='space-y-2'>
							<Label htmlFor='edit-provider-download-url'>Download URL (optional)</Label>
							<Input
								id='edit-provider-download-url'
								placeholder='https://example.com/server.jar'
								value={settingsForm.provider.download_url ?? ''}
								onChange={(event) =>
									updateProvider((provider) => ({
										...provider,
										download_url: event.target.value.trim() || undefined,
									}))
								}
							/>
						</div>
					</div>
				</SettingsRow>
			)}

			<SettingsRow
				title='Supported telemetry'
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

			{isAdvanced && (
				<SettingsRow title='Telemetry target' description='The address mserve polls for telemetry.'>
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
