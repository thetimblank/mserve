import React from 'react';
import { TriangleAlert } from 'lucide-react';
import type { UnbackedWorlds } from '@/data/server-model';

/** How many folders the notice names before it counts the rest. */
const NAMED = 8;

/** Says which worlds in subfolders a backup leaves out, so none is missed silently. */
export const UnbackedWorldsNotice: React.FC<{ worlds?: UnbackedWorlds }> = ({ worlds }) => {
	if (!worlds || (worlds.folders.length === 0 && !worlds.incomplete)) return null;
	const rest = worlds.folders.length - NAMED;

	return (
		<div className='flex gap-3 rounded-2xl border-2 border-amber-500/40 bg-amber-500/10 p-4 text-sm'>
			<TriangleAlert className='size-5 shrink-0 text-amber-600 dark:text-amber-400' />
			<div className='flex min-w-0 flex-col gap-1'>
				<p className='font-medium'>Some worlds are not backed up</p>
				{worlds.folders.length > 0 && (
					<>
						<p className='break-words'>
							{worlds.folders.slice(0, NAMED).join(', ')}
							{rest > 0 && ` and ${rest} more`}
						</p>
						<p className='text-muted-foreground'>
							MSERVE leaves out worlds that look like copies, share a name with another world, are reached
							through a link, or are kept outside the server folder. Copy them by hand if you need them.
						</p>
					</>
				)}
				{worlds.incomplete && (
					<p className='text-muted-foreground'>
						This server has too many folders to search them all, so there may be more.
					</p>
				)}
			</div>
		</div>
	);
};
