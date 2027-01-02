import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { FolderOpen, RotateCcw, Trash } from 'lucide-react';
import * as React from 'react';
import { Link } from 'react-router-dom';
import { toast } from 'sonner';
import { Button } from '@/components/ui/button';
import { SettingsRow, SettingsRows } from '@/components/settings/settings-row';
import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from '@/components/ui/input-group';
import { useUser } from '@/data/user';
import { getDefaultServersRootPath } from '@/lib/server-root-path';
import { examplePaths } from '@/lib/platform';
import { getDefaultExportDir } from '@/lib/export-folder';
import { getErrorMessage } from '@/lib/utils';
import { isAutoReportingEnabled, isReportingAvailable, setAutoReportingEnabled } from '@/lib/sentry';
import { isPublicIpLookupEnabled, setPublicIpLookupEnabled } from '@/hooks/use-ip-address';
import { Checkbox } from '@/components/ui/checkbox';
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

type SettingsDataSectionProps = {
	onClearAllData: () => void;
	/** False while any server runs: it would keep running with nothing left to stop it. */
	canClearAllData: boolean;
};

const SettingsDataSection: React.FC<SettingsDataSectionProps> = ({ onClearAllData, canClearAllData }) => {
	const { user, updateUserField } = useUser();
	const [serversRootPath, setServersRootPath] = React.useState(user.servers_root_path);
	const [defaultServersRootPath, setDefaultServersRootPath] = React.useState('');
	// Read from storage on every render. "Clear all data" keeps these switches off if they were.
	const [, rerender] = React.useReducer((count: number) => count + 1, 0);
	const sendsErrorReports = isReportingAvailable && isAutoReportingEnabled();

	const handleErrorReportsChange = (checked: boolean | 'indeterminate') => {
		setAutoReportingEnabled(checked === true);
		rerender();
	};

	const handlePublicIpLookupChange = (checked: boolean | 'indeterminate') => {
		setPublicIpLookupEnabled(checked === true);
		rerender();
	};

	React.useEffect(() => {
		setServersRootPath(user.servers_root_path || defaultServersRootPath);
	}, [defaultServersRootPath, user.servers_root_path]);

	React.useEffect(() => {
		let active = true;

		void getDefaultServersRootPath()
			.then((path) => {
				if (!active) return;
				setDefaultServersRootPath(path);
			})
			.catch(() => {
				if (!active) return;
				setDefaultServersRootPath('');
			});

		return () => {
			active = false;
		};
	}, []);

	const [defaultExportDir, setDefaultExportDir] = React.useState('');
	const [exportFolderDraft, setExportFolderDraft] = React.useState(user.export_folder ?? '');

	React.useEffect(() => {
		setExportFolderDraft(user.export_folder ?? '');
	}, [user.export_folder]);

	React.useEffect(() => {
		let active = true;
		getDefaultExportDir()
			.then((path) => active && setDefaultExportDir(path))
			.catch(() => active && setDefaultExportDir(''));
		return () => {
			active = false;
		};
	}, []);

	// Autosaves on blur. Empty means the Downloads folder.
	const commitExportFolder = () => {
		const normalized = exportFolderDraft.trim();
		if (normalized !== (user.export_folder ?? '')) {
			updateUserField('export_folder', normalized || null);
		}
		setExportFolderDraft(normalized);
	};

	const handleBrowseExportFolder = async () => {
		try {
			const selected = await openDialog({
				directory: true,
				multiple: false,
				title: 'Choose export folder',
				defaultPath: user.export_folder ?? (defaultExportDir || undefined),
			});
			if (typeof selected === 'string') {
				updateUserField('export_folder', selected.trim() || null);
				setExportFolderDraft(selected.trim());
			}
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not open directory picker.'));
		}
	};

	const handleResetExportFolder = () => {
		updateUserField('export_folder', null);
		setExportFolderDraft('');
	};

	// Autosaves on blur. Empty input reverts to the last saved value.
	const commitServersRootPath = () => {
		const normalized = serversRootPath.trim();
		if (!normalized) {
			setServersRootPath(user.servers_root_path);
			return;
		}
		if (normalized !== user.servers_root_path) {
			updateUserField('servers_root_path', normalized);
		}
		setServersRootPath(normalized);
	};

	const handleResetServersRootPath = () => {
		const resetPath = defaultServersRootPath.trim();
		if (!resetPath) {
			toast.error('Could not resolve default server root path.');
			return;
		}

		updateUserField('servers_root_path', resetPath);
		setServersRootPath(resetPath);
		toast.success('Server root path reset to default.');
	};

	const isRootPathDefault =
		Boolean(defaultServersRootPath) && serversRootPath.trim() === defaultServersRootPath.trim();

	return (
		<SettingsRows>
			<SettingsRow
				title='Servers root path'
				htmlFor='settings-servers-root-path'
				description='Saved automatically. New servers are created as child folders in this directory.'>
				<InputGroup>
					<InputGroupInput
						id='settings-servers-root-path'
						className='font-mono'
						placeholder={examplePaths.serversRoot}
						value={serversRootPath}
						onChange={(event) => setServersRootPath(event.target.value)}
						onBlur={commitServersRootPath}
					/>
					<InputGroupAddon align='inline-end'>
						<InputGroupButton
							type='button'
							variant='ghost'
							size='icon-xs'
							aria-label='Reset to default'
							onClick={handleResetServersRootPath}
							disabled={isRootPathDefault}>
							<RotateCcw />
						</InputGroupButton>
					</InputGroupAddon>
				</InputGroup>
			</SettingsRow>

			<SettingsRow
				title='Export folder'
				htmlFor='settings-export-folder'
				description='Saved automatically. Exported worlds are saved here. Leave empty to use your Downloads folder.'>
				<InputGroup>
					<InputGroupInput
						id='settings-export-folder'
						className='font-mono'
						placeholder={defaultExportDir || examplePaths.exportFolder}
						value={exportFolderDraft}
						onChange={(event) => setExportFolderDraft(event.target.value)}
						onBlur={commitExportFolder}
					/>
					<InputGroupAddon align='inline-end'>
						<InputGroupButton
							type='button'
							variant='ghost'
							size='icon-xs'
							aria-label='Browse for export folder'
							onClick={() => void handleBrowseExportFolder()}>
							<FolderOpen />
						</InputGroupButton>
						<InputGroupButton
							type='button'
							variant='ghost'
							size='icon-xs'
							aria-label='Reset to Downloads'
							onClick={handleResetExportFolder}
							disabled={!user.export_folder && !exportFolderDraft}>
							<RotateCcw />
						</InputGroupButton>
					</InputGroupAddon>
				</InputGroup>
			</SettingsRow>

			<SettingsRow
				title='Send error reports automatically'
				htmlFor='settings-send-error-reports'
				description={
					<>
						{isReportingAvailable
							? 'When the app hits an unexpected error, mserve sends it privately to the developer through Sentry: the error message and stack trace, the app version, your operating system and WebView version, and the pages and app commands used just before. mserve removes the home folder names, IP addresses and passwords it recognizes, but a message can still name a server or player. Reports you send from the Feedback page are not affected by this setting.'
							: 'This build of mserve has no error reporting, so nothing is sent.'}{' '}
						<Link to='/settings#privacy' className='font-medium text-foreground underline underline-offset-4'>
							Privacy Policy
						</Link>
					</>
				}
				control={
					<Checkbox
						id='settings-send-error-reports'
						checked={sendsErrorReports}
						disabled={!isReportingAvailable}
						onCheckedChange={handleErrorReportsChange}
					/>
				}
			/>

			<SettingsRow
				title='Look up my public IP address'
				htmlFor='settings-public-ip-lookup'
				description={
					<>
						mserve asks the website ipify.org for the address your friends join with, and shows it on a
						server&apos;s Overview, in the help and in the hosting guide. If you turn this off, mserve
						won&apos;t show your public IP address. You&apos;ll have to look it up yourself to share it with
						friends or finish the hosting guide. Servers, tunnels and port forwarding keep working.
					</>
				}
				control={
					<Checkbox
						id='settings-public-ip-lookup'
						checked={isPublicIpLookupEnabled()}
						onCheckedChange={handlePublicIpLookupChange}
					/>
				}
			/>

			<SettingsRow
				title='Clear all data'
				description={
					canClearAllData
						? 'Remove every server and network from mserve, disconnect playit.gg, delete all server statistics and restore all settings to their defaults. Error reports and the public IP lookup stay off if you turned them off. Server folders, backups and downloaded Java versions are not deleted.'
						: 'Stop every server before clearing all data.'
				}
				control={
					<AlertDialog>
						<AlertDialogTrigger asChild>
							<Button variant='destructive-secondary' disabled={!canClearAllData}>
								<Trash />
								Clear All Data
							</Button>
						</AlertDialogTrigger>
						<AlertDialogContent>
							<AlertDialogHeader>
								<AlertDialogTitle>Are you sure?</AlertDialogTitle>
								<AlertDialogDescription>
									This removes every server and network from mserve and restores all settings to their
									defaults. It also disconnects playit.gg and deletes the statistics of every server, so
									their charts start empty. Your account and tunnels on the playit.gg website stay.
									Server folders, backups and downloaded Java versions are not deleted.
								</AlertDialogDescription>
							</AlertDialogHeader>
							<AlertDialogFooter>
								<AlertDialogCancel>Cancel</AlertDialogCancel>
								<AlertDialogAction variant='destructive' className='capitalize' onClick={onClearAllData}>
									Clear All Data
								</AlertDialogAction>
							</AlertDialogFooter>
						</AlertDialogContent>
					</AlertDialog>
				}
			/>
		</SettingsRows>
	);
};

export default SettingsDataSection;
