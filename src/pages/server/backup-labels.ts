import { type Server } from '@/data/servers';
import type { BackupScopeItem } from '@/lib/mserve-schema';
import { getBackupNameFromPath } from './server-utils';

export type Backup = Server['backups'][number];

export const REASON_LABELS: Record<string, string> = {
	manual: 'Manual',
	on_start: 'Auto · on start',
	on_close: 'Auto · on close',
	interval: 'Auto · interval',
	scheduled: 'Toybox · scheduled',
	pre_restore: 'Safety · before restore',
};

export const SCOPE_LABELS: Record<BackupScopeItem, string> = {
	worlds: 'Worlds',
	plugins: 'Plugins',
	mods: 'Mods',
	configs: 'Configs',
};

export const backupDisplayName = (backup: Backup) => backup.name || getBackupNameFromPath(backup.directory);

/** Human summary of the active retention rules, shown under the header. */
export const buildRetentionSummary = (server: Server): string => {
	const parts: string[] = [];
	parts.push(server.backup_policy === 'smart' ? 'Smart retention' : 'Simple retention');
	if (server.backup_max_count > 0) parts.push(`keep ≤ ${server.backup_max_count}`);
	if (server.backup_max_age_days > 0) parts.push(`delete after ${server.backup_max_age_days}d`);
	parts.push(`${server.storage_limit} GB limit`);
	return parts.join(' · ');
};
