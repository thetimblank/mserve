import React from 'react';
import { Download, RotateCcw } from 'lucide-react';
import { useExperience } from '@/data/user';
import { useJavaDownload } from '@/data/java-download';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { Textarea } from '@/components/ui/textarea';
import { isJavaCompatible, parseJdkVersions } from '@/lib/java-compatibility';
import { createProvider, getProviderDisplayName, isServerProvider, PROVIDER_NAMES } from '@/lib/server-provider';
import { examplePaths } from '@/lib/platform';
import { parseCustomFlagsInput } from '@/pages/server/server-utils';
import JavaRuntimeSelect from '../java-runtime-select';
import { HelpButton } from '../help/help-button';
import { PendingBadge } from '../pending-settings/pending-badge';
import { usePendingSettings } from '../pending-settings/pending-settings-context';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell, SettingsErrorNote } from './section-shell';

/**
 * The beginner Java picker: no runtime list, only the automatic choice. Offers a
 * download when no installed runtime fits, and a way back to automatic for a
 * server pinned to a specific runtime at a higher level.
 */
const AutomaticJavaRuntime: React.FC = () => {
	const { javaResolution, settingsForm, updateSettingsField, isFormLocked } = useEditServerSettings();
	const { ensureJava } = useJavaDownload();
	const { requirement } = javaResolution;
	const neededMajor = requirement.recommendedMajor;

	if (settingsForm.java_installation.trim() !== '') {
		return (
			<div className='space-y-3'>
				<p className='text-sm text-muted-foreground'>
					This server is set to a specific Java runtime. Switch to automatic to let mserve pick a
					compatible one.
				</p>
				<Button
					type='button'
					variant='secondary'
					onClick={() => updateSettingsField('java_installation', '')}
					disabled={isFormLocked}>
					<RotateCcw /> Use automatic
				</Button>
			</div>
		);
	}

	// Same rule as the quick-start surfaces: only offer a download when the
	// fallback runtime is known (not guessed) to be too old.
	const fallbackMajor = javaResolution.status === 'resolved' ? javaResolution.majorVersion : null;
	const isKnownIncompatible =
		fallbackMajor !== null &&
		requirement.confidence === 'high' &&
		!isJavaCompatible(fallbackMajor, requirement);

	if (javaResolution.status === 'missing' || isKnownIncompatible) {
		return (
			<div className='space-y-3'>
				<p className='text-sm text-muted-foreground'>
					{isKnownIncompatible
						? `This server needs Java ${neededMajor}. The newest installed version (Java ${fallbackMajor}) is too old.`
						: `This server needs Java ${neededMajor}, which isn't installed yet.`}
				</p>
				<Button type='button' onClick={() => void ensureJava(neededMajor)} disabled={isFormLocked}>
					<Download /> Download Java {neededMajor}
				</Button>
			</div>
		);
	}

	return (
		<p className='text-sm text-muted-foreground'>
			{javaResolution.pinned
				? 'This server uses the default Java runtime chosen in Settings.'
				: 'mserve picks a compatible Java version for this server automatically.'}
		</p>
	);
};

/** The provider grid (Advanced only): metadata that drives telemetry and runtime compatibility hints. */
const ProviderSettingsRow: React.FC = () => {
	const { server, settingsForm, updateProvider, jdkVersionsDraft, setJdkVersionsDraft } =
		useEditServerSettings();
	const { pendingProviderFields } = usePendingSettings();
	const isProviderPending = [...pendingProviderFields].some((field) => field !== 'supported_telemetry');

	return (
			<SettingsRow
				title='Provider'
				titleAddon={<PendingBadge show={isProviderPending} />}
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
	);
};

export const JavaProviderSettingsSection: React.FC = () => {
	const {
		globalJavaDefault,
		javaRuntimes,
		effectiveJavaRuntimeLabel,
		customFlagsDraft,
		setCustomFlagsDraft,
		runCommandPreview,
		settingsForm,
		updateSettingsField,
	} = useEditServerSettings();
	const { isBeginner, isAdvanced } = useExperience();
	const { isMservePending } = usePendingSettings();
	const isJavaPending = isMservePending('java_installation');

	return (
		<SectionShell>
			<SettingsRow
				title='Java runtime'
				htmlFor={isBeginner ? undefined : 'edit-java-runtime'}
				titleAddon={
					<>
						<HelpButton topic='java' />
						{effectiveJavaRuntimeLabel && (
							<span className='rounded-full bg-accent px-2 py-1 text-xs font-medium text-accent-foreground'>
								{effectiveJavaRuntimeLabel}
							</span>
						)}
						<PendingBadge show={isJavaPending} />
					</>
				}
				description={
					isBeginner ? undefined : (
						<>
							Pick which detected JDK runs this server. "Automatic" uses the global default:{' '}
							<span className='font-mono'>{globalJavaDefault}</span>
						</>
					)
				}>
				{isBeginner ? (
					<AutomaticJavaRuntime />
				) : (
					<JavaRuntimeSelect
						id='edit-java-runtime'
						provider={settingsForm.provider}
						javaRuntimes={javaRuntimes}
						value={settingsForm.java_installation}
						onChange={(next) => updateSettingsField('java_installation', next)}
					/>
				)}
				<SettingsErrorNote />
			</SettingsRow>

			{isAdvanced && (
				<SettingsRow
					title='Java installation override'
					htmlFor='edit-java-installation'
					titleAddon={<PendingBadge show={isJavaPending} />}
					description={
						<>
							Point to a specific <span className='font-mono'>java</span> executable. Leave blank to
							use the dropdown / global default.
						</>
					}>
					<Input
						className='font-mono'
						id='edit-java-installation'
						placeholder={examplePaths.javaExecutable}
						value={settingsForm.java_installation}
						onChange={(event) => updateSettingsField('java_installation', event.target.value)}
					/>
				</SettingsRow>
			)}

			{isAdvanced && (
				<SettingsRow
					title='Extra launch flags'
					htmlFor='edit-custom-flags'
					titleAddon={<PendingBadge show={isMservePending('custom_flags')} />}
					description='One flag per line. Java options (like -XX:… or -D…) go to Java, anything else (like --nogui) goes to the server.'>
					<Textarea
						id='edit-custom-flags'
						className='min-h-32 font-mono'
						placeholder='--nogui'
						value={customFlagsDraft}
						onChange={(event) => {
							const nextValue = event.target.value;
							setCustomFlagsDraft(nextValue);
							updateSettingsField('custom_flags', parseCustomFlagsInput(nextValue));
						}}
					/>
					<div className='space-y-2'>
						<p className='text-sm font-medium'>Resolved start command preview</p>
						<p className='font-mono text-xs px-3 py-1 border-2 border-border rounded-md'>
							{runCommandPreview}
						</p>
					</div>
				</SettingsRow>
			)}

			{isAdvanced && <ProviderSettingsRow />}
		</SectionShell>
	);
};
