import { Download, RefreshCcw } from 'lucide-react';
import { Button } from '@/components/ui/button';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
	AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Skeleton } from '@/components/ui/skeleton';
import { SettingsRow, SettingsRows } from '@/components/settings/settings-row';
import { ReleaseNotes } from '@/components/release-notes';
import { isWindows } from '@/lib/platform';
import { getReleaseNotes, toReleaseVersion } from '@/lib/release-notes';

type SettingsUpdateSectionProps = {
	currentVersion: string;
	isVersionReady: boolean;
	updateMessage: string;
	errorMessage: string | null;
	isCheckingUpdate: boolean;
	isInstallingUpdate: boolean;
	availableUpdateVersion: string | null;
	/** `Update.body` of the available update: untrusted text. */
	availableUpdateNotes: string | null;
	onCheckForUpdates: () => Promise<void> | void;
	onInstallUpdate: () => Promise<void> | void;
	/** Servers whose process is running: installing on Windows closes mserve, so they stop first. */
	liveServerNames: string[];
};

const SettingsUpdateSection: React.FC<SettingsUpdateSectionProps> = ({
	currentVersion,
	isVersionReady,
	updateMessage,
	errorMessage,
	isCheckingUpdate,
	isInstallingUpdate,
	availableUpdateVersion,
	availableUpdateNotes,
	onCheckForUpdates,
	onInstallUpdate,
	liveServerNames,
}) => {
	const installLabel = isInstallingUpdate
		? 'Installing...'
		: availableUpdateVersion
			? `Install ${availableUpdateVersion}`
			: 'Install update';
	const installDisabled = !availableUpdateVersion || isCheckingUpdate || isInstallingUpdate;
	const installIcon = <Download className={isInstallingUpdate ? 'animate-bounce size-4' : 'size-4'} />;
	// Only the Windows installer closes mserve. On Linux the new version waits for the next launch,
	// and the close warning covers running servers then.
	const serversToWarnAbout = isWindows ? liveServerNames : [];
	const installedNotes = isVersionReady ? getReleaseNotes(currentVersion) : null;

	return (
		<SettingsRows>
			<SettingsRow
				title={isVersionReady ? `Current version: ${currentVersion}` : <Skeleton className='h-5 w-56' />}
				description={
					<span className={errorMessage ? 'text-destructive' : undefined}>{updateMessage}</span>
				}>
				<div className='flex flex-wrap items-center gap-3'>
					<Button
						variant='secondary'
						onClick={onCheckForUpdates}
						disabled={isCheckingUpdate || isInstallingUpdate}>
						<RefreshCcw className={isCheckingUpdate ? 'animate-spin size-4' : 'size-4'} />
						{isCheckingUpdate ? 'Checking...' : 'Check for updates'}
					</Button>
					{serversToWarnAbout.length > 0 ? (
						<AlertDialog>
							<AlertDialogTrigger asChild>
								<Button disabled={installDisabled}>
									{installIcon}
									{installLabel}
								</Button>
							</AlertDialogTrigger>
							<AlertDialogContent>
								<AlertDialogHeader>
									<AlertDialogTitle>Stop your servers and install?</AlertDialogTitle>
									<AlertDialogDescription>
										Installing the update closes MSERVE. It first stops{' '}
										{serversToWarnAbout.join(', ')} so the world and player data are saved. Players
										will be disconnected.
									</AlertDialogDescription>
								</AlertDialogHeader>
								<AlertDialogFooter>
									<AlertDialogCancel>Cancel</AlertDialogCancel>
									<AlertDialogAction onClick={() => void onInstallUpdate()}>
										Stop servers and install
									</AlertDialogAction>
								</AlertDialogFooter>
							</AlertDialogContent>
						</AlertDialog>
					) : (
						<Button onClick={onInstallUpdate} disabled={installDisabled}>
							{installIcon}
							{installLabel}
						</Button>
					)}
				</div>
			</SettingsRow>
			{availableUpdateVersion && availableUpdateNotes?.trim() && (
				<SettingsRow title={`What's in ${availableUpdateVersion}`}>
					<ReleaseNotes notes={availableUpdateNotes} />
				</SettingsRow>
			)}
			{installedNotes && (
				<SettingsRow title={`What's new in ${toReleaseVersion(currentVersion)}`}>
					<ReleaseNotes notes={installedNotes} />
				</SettingsRow>
			)}
		</SettingsRows>
	);
};

export default SettingsUpdateSection;
