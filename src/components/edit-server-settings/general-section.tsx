import React from 'react';
import { Download, FolderOpen, RefreshCcw } from 'lucide-react';
import { useExperience } from '@/data/user';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { examplePaths } from '@/lib/platform';
import { getServerNameFromDirectory } from '@/lib/mserve-server-mapper';
import RamSelector from '../ram-selector';
import JarDownloadModal from '@/components/jar-browser/jar-download-modal';
import ServerJarUpdateSection from '@/components/server-jar-update-section';
import { HelpButton } from '../help/help-button';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell, SettingsErrorNote } from './section-shell';

export const GeneralSettingsSection: React.FC = () => {
	const {
		server,
		settingsForm,
		updateSettingsField,
		onManualSync,
		isFormLocked,
		isOffline,
		isJarModalOpen,
		setIsJarModalOpen,
		handleProviderJarDownloaded,
		pickSwapJarFile,
	} = useEditServerSettings();
	const { isAdvanced } = useExperience();

	const currentName = getServerNameFromDirectory(settingsForm.new_directory || server.directory);

	const handleNameChange = (newName: string) => {
		const base = server.directory;
		const lastSep = Math.max(base.lastIndexOf('/'), base.lastIndexOf('\\'));
		const parent = lastSep >= 0 ? base.slice(0, lastSep + 1) : '';
		updateSettingsField('new_directory', parent + newName);
	};

	return (
		<>
			<SectionShell>
				<SettingsRow
					title='Server name'
					htmlFor='edit-server-name'
					description={isAdvanced ? 'Renaming also renames the server folder on disk.' : undefined}>
					<div className='space-y-2'>
						<Input
							id='edit-server-name'
							placeholder='MyServer'
							value={currentName}
							onChange={(event) => handleNameChange(event.target.value)}
						/>
						<SettingsErrorNote />
					</div>
				</SettingsRow>

				<SettingsRow
					title='Memory (RAM)'
					titleAddon={<HelpButton topic='ram' />}
					description='How much memory the server is allowed to use.'>
					<RamSelector
						provider={settingsForm.provider}
						ram={settingsForm.ram}
						ramMode={settingsForm.ram_mode}
						directory={server.directory}
						updateField={updateSettingsField}
					/>
				</SettingsRow>

				<SettingsRow
					title='Auto restart'
					htmlFor='edit-auto-restart'
					description='Restart the server when it crashes or closes unexpectedly. Runs in the background, so it works with this window closed, and pauses after repeated crashes in a short window so a broken server can’t loop forever.'
					control={
						<Checkbox
							id='edit-auto-restart'
							checked={settingsForm.auto_restart}
							onCheckedChange={(checked) =>
								updateSettingsField('auto_restart', typeof checked === 'boolean' ? checked : false)
							}
						/>
					}
				/>

				<ServerJarUpdateSection server={server} disabled={isFormLocked || !isOffline} />

				<SettingsRow
					title='Swap server jar'
					htmlFor={isAdvanced ? 'edit-jar-swap' : undefined}
					description='Download a newer build straight from the provider, or point to a jar file on disk. The jar is swapped in when you save.'
					control={
						<>
							<Button
								type='button'
								variant='secondary'
								onClick={() => setIsJarModalOpen(true)}
								disabled={isFormLocked}>
								<Download /> Download
							</Button>
							{isAdvanced && (
								<Button type='button' variant='secondary' onClick={pickSwapJarFile} disabled={isFormLocked}>
									<FolderOpen /> Browse
								</Button>
							)}
						</>
					}>
					{isAdvanced && (
						<Input
							id='edit-jar-swap'
							placeholder={examplePaths.serverJar}
							value={settingsForm.jar_swap_path}
							onChange={(event) => updateSettingsField('jar_swap_path', event.target.value)}
						/>
					)}
					{settingsForm.jar_swap_path.trim().length > 0 && (
						<p className='text-sm text-muted-foreground break-all'>
							Pending jar: {settingsForm.jar_swap_path}
						</p>
					)}
				</SettingsRow>

				<SettingsRow
					title='Sync mserve.json'
					description='Refresh the stored configuration and rebuild it if the file is missing.'
					control={
						<Button variant='secondary' onClick={onManualSync} disabled={isFormLocked || !isOffline}>
							<RefreshCcw />
							<span>Sync mserve.json</span>
						</Button>
					}
				/>
			</SectionShell>

			<JarDownloadModal
				open={isJarModalOpen}
				onOpenChange={setIsJarModalOpen}
				onDownloaded={handleProviderJarDownloaded}
			/>
		</>
	);
};
