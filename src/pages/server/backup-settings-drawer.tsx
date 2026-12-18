import React from 'react';
import { StorageLimitField } from '@/components/storage-limit-field';
import { Button } from '@/components/ui/button';
import { Label } from '@/components/ui/label';
import {
	Drawer,
	DrawerContent,
	DrawerDescription,
	DrawerFooter,
	DrawerHeader,
	DrawerTitle,
} from '@/components/ui/drawer';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { DurationPicker } from '@/components/duration-picker';
import { type Server } from '@/data/servers';
import type { AutoBackupMode, BackupPolicy, BackupScopeItem } from '@/lib/mserve-schema';
import { getServerProviderCapabilities } from '@/lib/server-provider-capabilities';
import type { BackupSettingsUpdate } from './hooks/use-server-backup-actions';
import { toggleBackupMode } from './server-utils';
import {
	AUTO_BACKUP_INTERVAL_PRESETS_MINUTES,
	DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES,
	DEFAULT_STORAGE_LIMIT_GB,
} from '@/lib/mserve-consts';
import { SCOPE_LABELS } from './backup-labels';

const SCOPE_DESCRIPTIONS: Record<BackupScopeItem, string> = {
	worlds: 'All active worlds, including their datapacks.',
	plugins: 'The plugins folder, including plugin configs and data.',
	mods: 'The mods folder.',
	configs: 'server.properties, whitelist/ops, YAML configs and the config folder.',
};

const BACKUP_TRIGGERS: { value: AutoBackupMode; label: string; description: string }[] = [
	{ value: 'on_start', label: 'When the server starts', description: 'Snapshot right after startup.' },
	{ value: 'on_close', label: 'When the server stops', description: 'Snapshot after a clean stop or crash.' },
	{ value: 'interval', label: 'On a timer while running', description: 'Repeats while the server is online.' },
];

export const BackupSettingsDrawer: React.FC<{
	server: Server;
	open: boolean;
	onOpenChange: (open: boolean) => void;
	onSave: (settings: BackupSettingsUpdate) => Promise<void>;
}> = ({ server, open, onOpenChange, onSave }) => {
	const capabilities = React.useMemo(
		() => getServerProviderCapabilities(server.provider),
		[server.provider],
	);

	const [autoBackup, setAutoBackup] = React.useState<AutoBackupMode[]>(server.auto_backup);
	const [interval, setInterval] = React.useState(server.auto_backup_interval);
	const [scope, setScope] = React.useState<BackupScopeItem[]>(server.backup_scope);
	const [policy, setPolicy] = React.useState<BackupPolicy>(server.backup_policy);
	const [maxCount, setMaxCount] = React.useState(server.backup_max_count);
	const [maxAgeDays, setMaxAgeDays] = React.useState(server.backup_max_age_days);
	const [storageLimit, setStorageLimit] = React.useState(server.storage_limit);
	const [isSaving, setIsSaving] = React.useState(false);

	// Re-seed the form each time the sheet opens so stale edits don't linger.
	// Only on open: `server` is a new object on every telemetry sample.
	const serverRef = React.useRef(server);
	serverRef.current = server;
	React.useEffect(() => {
		if (!open) return;
		const current = serverRef.current;
		setAutoBackup(current.auto_backup);
		setInterval(current.auto_backup_interval);
		setScope(current.backup_scope);
		setPolicy(current.backup_policy);
		setMaxCount(current.backup_max_count);
		setMaxAgeDays(current.backup_max_age_days);
		setStorageLimit(current.storage_limit);
	}, [open]);

	// Mods only exist on modded servers; plugins only where a plugins folder
	// makes sense. Hiding irrelevant scopes keeps the sheet approachable.
	const visibleScopes = React.useMemo(
		() =>
			(Object.keys(SCOPE_LABELS) as BackupScopeItem[]).filter((item) => {
				if (item === 'mods') return capabilities.kind === 'modded';
				if (item === 'plugins') return capabilities.kind !== 'modded' && capabilities.kind !== 'vanilla';
				return true;
			}),
		[capabilities.kind],
	);

	const toggleTrigger = (mode: AutoBackupMode, enabled: boolean) => {
		setAutoBackup((current) => toggleBackupMode(current, mode, enabled));
	};

	const toggleScope = (item: BackupScopeItem, enabled: boolean) => {
		setScope((current) => {
			const next = enabled ? Array.from(new Set([...current, item])) : current.filter((entry) => entry !== item);
			return next;
		});
	};

	const parseCap = (value: string) => Math.max(0, Math.round(Number(value) || 0));

	const handleSave = async () => {
		if (scope.length === 0) return;
		setIsSaving(true);
		try {
			await onSave({
				auto_backup: autoBackup,
				auto_backup_interval: Math.max(1, Math.round(Number(interval) || DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES)),
				storage_limit: Math.max(1, Math.round(Number(storageLimit) || DEFAULT_STORAGE_LIMIT_GB)),
				backup_policy: policy,
				backup_max_count: maxCount,
				backup_max_age_days: maxAgeDays,
				backup_scope: scope,
			});
			onOpenChange(false);
		} catch {
			// Error toasts are handled by the callback.
		} finally {
			setIsSaving(false);
		}
	};

	return (
		<Drawer open={open} onOpenChange={onOpenChange} direction='right'>
			<DrawerContent className='!max-w-md'>
				<DrawerHeader>
					<DrawerTitle>Backup settings</DrawerTitle>
					<DrawerDescription>
						Changes apply to future backups. Retention runs immediately after saving.
					</DrawerDescription>
				</DrawerHeader>

				<div className='flex-1 space-y-6 overflow-y-auto px-4 pb-4'>
					<section>
						<p className='mb-2 text-xs font-bold uppercase tracking-wider text-muted-foreground'>
							Automatic backups
						</p>
						<div className='space-y-2'>
							{BACKUP_TRIGGERS.map((trigger) => (
								<label
									key={trigger.value}
									className='flex cursor-pointer items-start gap-3 rounded-xl border p-3 transition-colors hover:bg-muted/40'>
									<Checkbox
										className='mt-0.5'
										checked={autoBackup.includes(trigger.value)}
										onCheckedChange={(checked) => toggleTrigger(trigger.value, checked === true)}
									/>
									<span>
										<span className='block text-sm font-medium'>{trigger.label}</span>
										<span className='block text-xs text-muted-foreground'>{trigger.description}</span>
									</span>
								</label>
							))}
						</div>
						{autoBackup.includes('interval') && (
							<div className='mt-2 space-y-1.5'>
								<Label id='backup-interval-label'>Backup every</Label>
								<DurationPicker
									aria-labelledby='backup-interval-label'
									value={interval}
									presets={AUTO_BACKUP_INTERVAL_PRESETS_MINUTES}
									min={1}
									onValueChange={setInterval}
								/>
							</div>
						)}
					</section>

					<section>
						<p className='mb-2 text-xs font-bold uppercase tracking-wider text-muted-foreground'>
							What to include
						</p>
						<div className='space-y-2'>
							{visibleScopes.map((item) => (
								<label
									key={item}
									className='flex cursor-pointer items-start gap-3 rounded-xl border p-3 transition-colors hover:bg-muted/40'>
									<Checkbox
										className='mt-0.5'
										checked={scope.includes(item)}
										onCheckedChange={(checked) => toggleScope(item, checked === true)}
									/>
									<span>
										<span className='block text-sm font-medium'>{SCOPE_LABELS[item]}</span>
										<span className='block text-xs text-muted-foreground'>{SCOPE_DESCRIPTIONS[item]}</span>
									</span>
								</label>
							))}
						</div>
						{scope.length === 0 && (
							<p className='mt-2 text-xs text-destructive'>Select at least one thing to back up.</p>
						)}
					</section>

					<section>
						<p className='mb-2 text-xs font-bold uppercase tracking-wider text-muted-foreground'>Retention</p>
						<div className='space-y-3'>
							<div className='space-y-1.5'>
								<Label>Cleanup policy</Label>
								<Select value={policy} onValueChange={(value) => setPolicy(value === 'simple' ? 'simple' : 'smart')}>
									<SelectTrigger className='w-full'>
										<SelectValue />
									</SelectTrigger>
									<SelectContent>
										<SelectItem value='smart'>Smart (recommended)</SelectItem>
										<SelectItem value='simple'>Simple (only the limits below)</SelectItem>
									</SelectContent>
								</Select>
								<p className='text-xs text-muted-foreground'>
									{policy === 'smart'
										? 'Keeps every backup from the last 2 days, then one per day, one per week, and one per month. Locked backups are always kept.'
										: 'Backups are only removed by the limits below (oldest first). Locked backups are always kept.'}
								</p>
							</div>

							<div className='grid grid-cols-2 gap-3'>
								<div className='space-y-1.5'>
									<Label htmlFor='backup-max-count'>Max backups</Label>
									<Input
										id='backup-max-count'
										type='number'
										min={0}
										value={maxCount}
										onChange={(event) => setMaxCount(parseCap(event.target.value))}
									/>
									<p className='text-[11px] text-muted-foreground'>0 = unlimited</p>
								</div>
								<div className='space-y-1.5'>
									<Label htmlFor='backup-max-age'>Max age (days)</Label>
									<Input
										id='backup-max-age'
										type='number'
										min={0}
										value={maxAgeDays}
										onChange={(event) => setMaxAgeDays(parseCap(event.target.value))}
									/>
									<p className='text-[11px] text-muted-foreground'>0 = unlimited</p>
								</div>
							</div>

							<StorageLimitField
								id='backup-storage-limit'
								label='Storage limit'
								description='Hard cap for all backups combined. Oldest unlocked backups are removed to stay under it.'
								value={storageLimit}
								onChange={setStorageLimit}
								directory={server.directory}
							/>
						</div>
					</section>
				</div>

				<DrawerFooter className='flex-row justify-end gap-2'>
					<Button variant='secondary' onClick={() => onOpenChange(false)}>
						Cancel
					</Button>
					<Button onClick={handleSave} disabled={isSaving || scope.length === 0}>
						Save settings
					</Button>
				</DrawerFooter>
			</DrawerContent>
		</Drawer>
	);
};
