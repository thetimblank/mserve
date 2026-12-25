import React from 'react';
import { Ban, Globe, ShieldMinus } from 'lucide-react';
import { BlurredIp, IpRevealToggle } from '@/components/blurred-ip';
import { Button } from '@/components/ui/button';
import { describeIpBan, type BannedEntry } from '@/lib/player-actions';

type Props = {
	entries: readonly BannedEntry[];
	disabled: boolean;
	onUnban: (entry: BannedEntry) => void;
};

/**
 * The players panel's Banned section: name bans and IP bans in one list. An
 * IP ban mserve made reads "Steve · IP banned"; addresses are blurred until
 * the eye in the header reveals them, which resets when the panel unmounts.
 */
export const BannedList: React.FC<Props> = ({ entries, disabled, onUnban }) => {
	const [ipRevealed, setIpRevealed] = React.useState(false);
	if (entries.length === 0) return null;
	const hasIps = entries.some((entry) => entry.kind === 'ip');

	return (
		<div className='border-t-2 px-6 py-3 dark:border-background/60'>
			<div className='flex items-center justify-between gap-2'>
				<h3 className='text-xs font-semibold uppercase tracking-wide text-muted-foreground'>Banned</h3>
				{hasIps && <IpRevealToggle revealed={ipRevealed} onRevealedChange={setIpRevealed} />}
			</div>
			<ul className='max-h-48 divide-y-2 overflow-y-auto app-scroll-area'>
				{entries.map((entry) => {
					const ipTitle = entry.kind === 'ip' ? describeIpBan(entry) : null;
					return (
						<li key={entry.key} className='flex items-center gap-3 py-2'>
							<span className='flex size-7 shrink-0 items-center justify-center rounded-lg bg-secondary text-muted-foreground [&_svg]:size-4'>
								{entry.kind === 'ip' ? <Globe /> : <Ban />}
							</span>
							<div className='min-w-0 flex-1'>
								{entry.kind === 'player' ? (
									<p className='truncate text-sm font-medium'>{entry.name}</p>
								) : ipTitle ? (
									<>
										<p className='truncate text-sm font-medium'>{ipTitle}</p>
										<BlurredIp ip={entry.ip} revealed={ipRevealed} className='text-xs text-muted-foreground' />
									</>
								) : (
									<>
										<BlurredIp ip={entry.ip} revealed={ipRevealed} className='text-sm font-medium' />
										<p className='text-xs text-muted-foreground'>IP banned</p>
									</>
								)}
							</div>
							<Button variant='secondary' size='sm' disabled={disabled} onClick={() => onUnban(entry)}>
								<ShieldMinus />
								Unban
							</Button>
						</li>
					);
				})}
			</ul>
		</div>
	);
};
