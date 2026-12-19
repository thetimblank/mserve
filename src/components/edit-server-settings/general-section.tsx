import React from 'react';
import { ArrowRightLeft, Download, FolderOpen, PencilLine, RefreshCcw } from 'lucide-react';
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
import { PendingBadge } from '../pending-settings/pending-badge';
import { usePendingSettings } from '../pending-settings/pending-settings-context';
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
		swapJarFromPath,
		moveServerDirectory,
		baselineForm,
	} = useEditServerSettings();
	const { isAdvanced } = useExperience();
	const { pending, isMservePending } = usePendingSettings();
	const pendingJarName = pending.jar?.sourceName;

	// Renaming renames the folder, so it waits for the Rename button (or Enter).
	const savedName = getServerNameFromDirectory(server.directory);
	const [nameDraft, setNameDraft] = React.useState(savedName);
	React.useEffect(() => setNameDraft(savedName), [savedName]);
	const trimmedName = nameDraft.trim();
	const canRename = isOffline && !isFormLocked && trimmedName.length > 0 && trimmedName !== savedName;

	const handleRename = () => {
		if (!canRename) return;
		const base = server.directory;
		const lastSep = Math.max(base.lastIndexOf('/'), base.lastIndexOf('\\'));
		const parent = lastSep >= 0 ? base.slice(0, lastSep + 1) : '';
		moveServerDirectory(parent + trimmedName);
	};

	const [jarPathDraft, setJarPathDraft] = React.useState('');
	const handleSwapJarPath = () => {
		if (!jarPathDraft.trim()) return;
		swapJarFromPath(jarPathDraft);
		setJarPathDraft('');
	};

	return (
		<>
			<SectionShell>
				<SettingsRow
					title='Server name'
					htmlFor='edit-server-name'
					description={
						!isOffline
							? 'Stop the server to rename it.'
							: isAdvanced
								? 'Renaming also renames the server folder on disk.'
								: undefined
					}>
					<div className='space-y-2'>
						<div className='flex gap-2'>
							<Input
								id='edit-server-name'
								placeholder='MyServer'
								value={nameDraft}
								disabled={!isOffline}
								onChange={(event) => setNameDraft(event.target.value)}
								onKeyDown={(event) => {
									if (event.key === 'Enter') handleRename();
								}}
							/>
							<Button type='button' variant='secondary' onClick={handleRename} disabled={!canRename}>
								<PencilLine /> Rename
							</Button>
						</div>
						<SettingsErrorNote />
					</div>
				</SettingsRow>

				<SettingsRow
					title='Memory (RAM)'
					titleAddon={
						<>
							<HelpButton topic='ram' />
							<PendingBadge show={isMservePending('ram') || isMservePending('ram_mode')} />
						</>
					}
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
					titleAddon={<PendingBadge show={isMservePending('auto_restart')} />}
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

				<ServerJarUpdateSection server={server} baseForm={baselineForm} disabled={isFormLocked} />

				<SettingsRow
					title='Swap server jar'
					htmlFor={isAdvanced ? 'edit-jar-swap' : undefined}
					titleAddon={<PendingBadge show={Boolean(pendingJarName)} />}
					description='Download a newer build straight from the provider, or point to a jar file on disk. The jar is swapped in right away, or on the next start while the server runs.'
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
						<div className='flex gap-2'>
							<Input
								id='edit-jar-swap'
								placeholder={examplePaths.serverJar}
								value={jarPathDraft}
								onChange={(event) => setJarPathDraft(event.target.value)}
								onKeyDown={(event) => {
									if (event.key === 'Enter') handleSwapJarPath();
								}}
							/>
							<Button
								type='button'
								variant='secondary'
								onClick={handleSwapJarPath}
								disabled={isFormLocked || !jarPathDraft.trim()}>
								<ArrowRightLeft /> Swap
							</Button>
						</div>
					)}
					{pendingJarName && (
						<p className='text-sm text-muted-foreground break-all'>
							{pendingJarName} is swapped in on the next start.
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
