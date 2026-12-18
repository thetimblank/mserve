import React from 'react';
import {
	Archive,
	ArchiveRestore,
	Clock3,
	HardDrive,
	Lock,
	LockOpen,
	Pencil,
	Settings2,
	Trash,
	TriangleAlert,
} from 'lucide-react';
import OpenFolderButton from '@/components/open-folder-button';
import EmptyState from '@/components/empty-state';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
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
import { Input } from '@/components/ui/input';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { type Server } from '@/data/servers';
import type { BackupScopeItem } from '@/lib/mserve-schema';
import { HelpButton } from '@/components/help/help-button';
import type { BackupSettingsUpdate } from './hooks/use-server-backup-actions';
import { formatBytes } from '@/lib/utils';
import {
	type Backup,
	backupDisplayName,
	buildRetentionSummary,
	REASON_LABELS,
	SCOPE_LABELS,
} from './backup-labels';
import { BackupSettingsDrawer } from './backup-settings-drawer';

type ServerBackupsTabProps = {
	backups: Backup[];
	server: Server;
	isBusy: boolean;
	isOnline: boolean;
	onCreateBackup: (name?: string) => Promise<void> | void;
	onRestoreBackup: (backupDirectory: string) => Promise<void> | void;
	onDeleteBackup: (backupDirectory: string) => Promise<void> | void;
	onSetBackupLocked: (backupDirectory: string, locked: boolean) => Promise<void> | void;
	onSaveBackupSettings: (settings: BackupSettingsUpdate) => Promise<void>;
	onClearAllBackups: () => Promise<void> | void;
};

const Chip: React.FC<{ children: React.ReactNode; tone?: 'default' | 'accent' | 'warning' }> = ({
	children,
	tone = 'default',
}) => (
	<span
		className={
			tone === 'accent'
				? 'rounded-md bg-primary/10 px-2 py-0.5 text-[11px] font-medium text-primary'
				: tone === 'warning'
					? 'rounded-md bg-amber-500/15 px-2 py-0.5 text-[11px] font-medium text-amber-600 dark:text-amber-400'
					: 'rounded-md bg-muted px-2 py-0.5 text-[11px] font-medium text-muted-foreground'
		}>
		{children}
	</span>
);

const ServerBackupsTab: React.FC<ServerBackupsTabProps> = ({
	backups,
	isBusy,
	isOnline,
	server,
	onCreateBackup,
	onRestoreBackup,
	onDeleteBackup,
	onSetBackupLocked,
	onSaveBackupSettings,
	onClearAllBackups,
}) => {
	const [isSettingsOpen, setIsSettingsOpen] = React.useState(false);
	const [isClearAllDialogOpen, setIsClearAllDialogOpen] = React.useState(false);
	const [isNameDialogOpen, setIsNameDialogOpen] = React.useState(false);
	const [backupName, setBackupName] = React.useState('');

	const totalSizeBytes = React.useMemo(
		() => backups.reduce((total, backup) => total + Math.max(0, Number(backup.size) || 0), 0),
		[backups],
	);
	const limitBytes = Math.max(1, server.storage_limit) * 1024 * 1024 * 1024;
	const usagePercent = Math.min(100, Math.round((totalSizeBytes / limitBytes) * 100));
	const lockedCount = React.useMemo(() => backups.filter((backup) => backup.locked).length, [backups]);
	const hasAutoBackups = server.auto_backup.length > 0;
	// Unset until the first scan.
	const worldsNotBackedUp = server.worlds
		.filter((world) => world.activated && world.backedUp === false)
		.map((world) => world.file);

	const handleCreateNamed = () => {
		const trimmed = backupName.trim();
		setIsNameDialogOpen(false);
		setBackupName('');
		void onCreateBackup(trimmed || undefined);
	};

	return (
		<div className='flex flex-col gap-4'>
			<div className='flex flex-wrap justify-between items-center gap-2 min-h-10'>
				<p className='text-2xl font-bold flex items-center gap-2'>
					<Archive />
					Backups
					<HelpButton topic='backups' />
				</p>
				<div className='flex flex-wrap justify-end gap-2'>
					<Button variant='secondary' onClick={() => setIsSettingsOpen(true)}>
						<Settings2 /> Settings
					</Button>
					<Button
						variant='destructive-secondary'
						onClick={() => setIsClearAllDialogOpen(true)}
						disabled={isBusy || isOnline || backups.length === 0}>
						<Trash /> Clear all
					</Button>
					<Button
						variant='secondary'
						onClick={() => setIsNameDialogOpen(true)}
						disabled={isBusy || isOnline}>
						<Pencil /> Create named backup
					</Button>
					<Button onClick={() => void onCreateBackup()} disabled={isBusy || isOnline}>
						<Archive /> Create backup
					</Button>
				</div>
			</div>

			<div className='rounded-2xl border-2 bg-card p-4 dark:border-none dark:bg-secondary/40'>
				<div className='flex flex-wrap items-center justify-between gap-2 text-sm'>
					<span className='font-medium'>
						{backups.length} backup{backups.length === 1 ? '' : 's'}
						{lockedCount > 0 && (
							<span className='text-muted-foreground'> · {lockedCount} locked</span>
						)}
					</span>
					<span className='text-muted-foreground'>
						{formatBytes(totalSizeBytes)} of {server.storage_limit} GB used
					</span>
				</div>
				<div className='mt-2 h-2 overflow-hidden rounded-full bg-muted'>
					<div
						className={usagePercent >= 90 ? 'h-full bg-destructive' : 'h-full bg-primary'}
						style={{ width: `${Math.max(usagePercent, totalSizeBytes > 0 ? 2 : 0)}%` }}
					/>
				</div>
				<p className='mt-2 text-xs text-muted-foreground'>{buildRetentionSummary(server)}</p>
			</div>

			{worldsNotBackedUp.length > 0 && (
				<div
					role='note'
					className='flex items-start gap-2 rounded-md border-2 border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-700 dark:text-amber-400'>
					<TriangleAlert className='mt-0.5 size-4 shrink-0' />
					<p>
						Backups don’t include these worlds: {worldsNotBackedUp.join(', ')}. This server keeps them in a
						separate world folder, and mserve only backs up worlds in the main server folder. Copy them
						yourself to keep them safe.
					</p>
				</div>
			)}

			{isOnline && (
				<p className='text-xs text-muted-foreground'>
					Manual backups and restores are disabled while the server is running. Automatic backups still run.
				</p>
			)}

			{backups.length === 0 ? (
				<EmptyState
					icon={<Archive />}
					title='No backups yet'
					description={
						hasAutoBackups
							? 'Automatic backups are on. Back up now if you want a copy right away.'
							: 'Back up now, or turn on automatic backups on start, on stop, or on a timer.'
					}
					action={{
						label: 'Back up now',
						icon: Archive,
						onClick: () => void onCreateBackup(),
						disabled: isBusy || isOnline,
					}}
					secondaryAction={{
						label: hasAutoBackups ? 'Backup settings' : 'Turn on automatic backups',
						icon: hasAutoBackups ? Settings2 : Clock3,
						onClick: () => setIsSettingsOpen(true),
					}}
				/>
			) : (
				backups.map((backup) => (
					<Card key={backup.directory}>
						<CardHeader className='border-b-2 border-b-border'>
							<div className='flex items-start justify-between gap-4'>
								<CardTitle className='flex flex-wrap items-center gap-2'>
									{backupDisplayName(backup)}
									{backup.locked && (
										<Chip tone='accent'>
											<Lock className='mr-1 inline size-3' />
											Locked
										</Chip>
									)}
									{backup.reason && <Chip>{REASON_LABELS[backup.reason] ?? backup.reason}</Chip>}
								</CardTitle>
								<Tooltip>
									<TooltipTrigger asChild>
										<Button
											variant='ghost'
											size='icon'
											disabled={isBusy}
											onClick={() => void onSetBackupLocked(backup.directory, !backup.locked)}>
											{backup.locked ? <Lock /> : <LockOpen />}
											<span className='sr-only'>{backup.locked ? 'Unlock backup' : 'Lock backup'}</span>
										</Button>
									</TooltipTrigger>
									<TooltipContent>
										<p className='font-bold'>
											{backup.locked
												? 'Unlock (retention may remove it again)'
												: 'Lock (retention will never remove it)'}
										</p>
									</TooltipContent>
								</Tooltip>
							</div>
							<CardDescription className='flex flex-wrap items-center gap-x-6 gap-y-2'>
								<Tooltip>
									<TooltipTrigger asChild>
										<div className='flex items-center lg:text-lg gap-2'>
											<HardDrive className='size-4' />
											{formatBytes(backup.size)}
										</div>
									</TooltipTrigger>
									<TooltipContent>
										<p className='font-bold'>Backup Size</p>
									</TooltipContent>
								</Tooltip>

								<Tooltip>
									<TooltipTrigger asChild>
										<div className='flex items-center lg:text-lg gap-2'>
											<Clock3 className='size-4' />
											{backup.created_at.toLocaleString()}
										</div>
									</TooltipTrigger>
									<TooltipContent>
										<p className='font-bold'>Exact time Created</p>
									</TooltipContent>
								</Tooltip>

								{backup.contents && backup.contents.length > 0 && (
									<span className='flex items-center gap-1.5'>
										{backup.contents.map((item) => (
											<Chip key={item}>{SCOPE_LABELS[item as BackupScopeItem] ?? item}</Chip>
										))}
									</span>
								)}
							</CardDescription>
						</CardHeader>
						<CardContent className='flex flex-wrap gap-2'>
							<OpenFolderButton targetPath={backup.directory} disabled={isBusy} />
							<AlertDialog>
								<AlertDialogTrigger asChild>
									<Button variant='secondary' disabled={isBusy || isOnline}>
										<ArchiveRestore />
										Restore
									</Button>
								</AlertDialogTrigger>
								<AlertDialogContent>
									<AlertDialogHeader>
										<AlertDialogTitle>Restore this backup?</AlertDialogTitle>
										<AlertDialogDescription>
											This restores{' '}
											{backup.contents && backup.contents.length > 0
												? backup.contents
														.map((item) => (SCOPE_LABELS[item as BackupScopeItem] ?? item).toLowerCase())
														.join(', ')
												: 'the backup contents'}{' '}
											from {backup.created_at.toLocaleString()}. A safety backup of the current state is
											created first.
										</AlertDialogDescription>
									</AlertDialogHeader>
									<AlertDialogFooter>
										<AlertDialogCancel>Cancel</AlertDialogCancel>
										<AlertDialogAction onClick={() => onRestoreBackup(backup.directory)}>
											Restore Backup
										</AlertDialogAction>
									</AlertDialogFooter>
								</AlertDialogContent>
							</AlertDialog>
							<AlertDialog>
								<AlertDialogTrigger asChild>
									<Button variant='destructive-secondary' disabled={isBusy || isOnline}>
										<Trash />
										Delete
									</Button>
								</AlertDialogTrigger>
								<AlertDialogContent>
									<AlertDialogHeader>
										<AlertDialogTitle>Delete backup?</AlertDialogTitle>
										<AlertDialogDescription>
											{backup.locked
												? 'This backup is locked, but a manual delete still moves it to your recycle bin.'
												: 'This moves the backup to your recycle bin.'}
										</AlertDialogDescription>
									</AlertDialogHeader>
									<AlertDialogFooter>
										<AlertDialogCancel>Cancel</AlertDialogCancel>
										<AlertDialogAction
											variant='destructive'
											onClick={() => onDeleteBackup(backup.directory)}>
											Delete Backup
										</AlertDialogAction>
									</AlertDialogFooter>
								</AlertDialogContent>
							</AlertDialog>
						</CardContent>
					</Card>
				))
			)}

			<BackupSettingsDrawer
				server={server}
				open={isSettingsOpen}
				onOpenChange={setIsSettingsOpen}
				onSave={onSaveBackupSettings}
			/>

			<AlertDialog open={isNameDialogOpen} onOpenChange={setIsNameDialogOpen}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>Create named backup</AlertDialogTitle>
						<AlertDialogDescription>
							Give this backup a label so it's easy to find later (e.g. "before 1.21 update").
						</AlertDialogDescription>
					</AlertDialogHeader>
					<Input
						autoFocus
						placeholder='Backup name'
						value={backupName}
						maxLength={80}
						onChange={(event) => setBackupName(event.target.value)}
						onKeyDown={(event) => {
							if (event.key === 'Enter') handleCreateNamed();
						}}
					/>
					<AlertDialogFooter>
						<AlertDialogCancel onClick={() => setBackupName('')}>Cancel</AlertDialogCancel>
						<AlertDialogAction onClick={handleCreateNamed} disabled={isBusy || isOnline}>
							Create Backup
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>

			<AlertDialog open={isClearAllDialogOpen} onOpenChange={setIsClearAllDialogOpen}>
				<AlertDialogContent>
					<AlertDialogHeader>
						<AlertDialogTitle>Delete all backups?</AlertDialogTitle>
						<AlertDialogDescription>
							This moves every backup to your recycle bin
							{lockedCount > 0
								? `, including ${lockedCount} locked backup${lockedCount === 1 ? '' : 's'}.`
								: '.'}
						</AlertDialogDescription>
					</AlertDialogHeader>
					<AlertDialogFooter>
						<AlertDialogCancel>Cancel</AlertDialogCancel>
						<AlertDialogAction
							variant='destructive'
							onClick={() => {
								void onClearAllBackups();
								setIsClearAllDialogOpen(false);
							}}
							disabled={isBusy || isOnline}>
							Clear all Backups
						</AlertDialogAction>
					</AlertDialogFooter>
				</AlertDialogContent>
			</AlertDialog>
		</div>
	);
};

export default React.memo(ServerBackupsTab);
