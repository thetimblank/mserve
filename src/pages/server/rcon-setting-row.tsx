import React from 'react';
import { TriangleAlert } from 'lucide-react';

import { Checkbox } from '@/components/ui/checkbox';
import { SettingsRow } from '@/components/settings/settings-row';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import type { Server } from '@/data/servers';

import { useServerRcon } from './hooks/use-server-rcon';

/** What stops working while mserve doesn't use RCON. Keep in step with the README's RCON table. */
export const RCON_OFF_SIDE_EFFECTS = [
	'No TPS in live stats or the Statistics tab.',
	'The players panel can’t show who is online or the keep inventory rule.',
	'If mserve closes while the server runs, it can’t stop it cleanly or send it commands when reopened. Only Force Kill works.',
] as const;

const RconOffWarning: React.FC<{ pending: boolean }> = ({ pending }) => (
	<div
		role='note'
		className='flex items-start gap-2 rounded-md border-2 border-amber-500/40 bg-amber-500/10 p-3 text-sm text-amber-700 dark:text-amber-400'>
		<TriangleAlert className='mt-0.5 size-4 shrink-0' />
		<div className='space-y-2'>
			<p>
				{pending
					? 'RCON turns off on the next start. mserve then turns it off in server.properties and won’t turn it back on, so you can edit the RCON settings there yourself. Without it:'
					: 'RCON is off. mserve turned it off in server.properties and won’t turn it back on, so you can edit the RCON settings there yourself. Without it:'}
			</p>
			<ul className='list-disc space-y-1 pl-4'>
				{RCON_OFF_SIDE_EFFECTS.map((effect) => (
					<li key={effect}>{effect}</li>
				))}
			</ul>
			<p>The console, player count, CPU and RAM still work for a server mserve started.</p>
		</div>
	</div>
);

/** The "Let mserve use RCON" row, shown on the Telemetry & RCON page for non-proxy servers. */
export const RconSettingRow: React.FC<{ server: Server; disabled: boolean }> = ({ server, disabled }) => {
	const rcon = useServerRcon(server.directory);
	const { isMservePending } = usePendingSettings();

	return (
		<SettingsRow
			title='Let mserve use RCON'
			htmlFor='rcon-enabled'
			titleAddon={<PendingBadge show={isMservePending('rcon_enabled')} />}
			description='mserve turns RCON on at every start and uses it for TPS, the players panel, and to stop or send commands to this server after mserve restarts. RCON listens on your network like the game port, protected by a random password.'
			control={
				<Checkbox
					id='rcon-enabled'
					checked={rcon.enabled ?? true}
					disabled={disabled || rcon.busy || rcon.enabled === null}
					onCheckedChange={(checked) => void rcon.setEnabled(checked === true)}
				/>
			}>
			{rcon.enabled === false && <RconOffWarning pending={isMservePending('rcon_enabled')} />}
		</SettingsRow>
	);
};
