import { formatDurationLong } from '@/lib/duration-utils';
import type { HostingChoice } from '@/lib/hosting-choice';
import type { AutoBackupMode } from '@/lib/mserve-schema';

/**
 * The automatic backup choice as one readable line for the Review slide:
 * `Every 2 hours, when it stops`, `When it stops`, or `Off`.
 */
export const describeAutoBackup = (modes: readonly AutoBackupMode[], intervalMinutes: number) => {
	const parts: string[] = [];
	if (modes.includes('interval')) parts.push(`every ${formatDurationLong(intervalMinutes)}`);
	if (modes.includes('on_close')) parts.push('when it stops');
	if (modes.includes('on_start')) parts.push('when it starts');
	if (parts.length === 0) return 'Off';
	const line = parts.join(', ');
	return line.charAt(0).toUpperCase() + line.slice(1);
};

/** The connect slide's pick as one line for the Review slide. */
export const describeHostingChoice = (choice: HostingChoice | null, upnpAutoForward: boolean) => {
	switch (choice) {
		case 'tunnel':
			return 'Tunnel (playit.gg)';
		case 'port-forward':
			return upnpAutoForward ? 'Port forwarding (mserve tries UPnP)' : 'Port forwarding (set up by hand)';
		case 'local':
			return 'Only my network';
		default:
			return '(not set)';
	}
};
