import React from 'react';
import { Download, RotateCcw } from 'lucide-react';
import { useExperience } from '@/data/user';
import { useJavaDownload } from '@/data/java-download';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Textarea } from '@/components/ui/textarea';
import { isJavaCompatible } from '@/lib/java-compatibility';
import { examplePaths } from '@/lib/platform';
import { parseCustomFlagsInput } from '@/pages/server/server-utils';
import JavaRuntimeSelect from '../java-runtime-select';
import { HelpButton } from '../help/help-button';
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

export const JavaSettingsSection: React.FC = () => {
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
		</SectionShell>
	);
};
