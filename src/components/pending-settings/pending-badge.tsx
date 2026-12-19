import React from 'react';
import { Clock } from 'lucide-react';

import { cn } from '@/lib/utils';

/** Marks a field whose shown value was saved while the server ran and applies on the next start. */
export const PendingBadge: React.FC<{ show?: boolean; className?: string }> = ({ show = true, className }) =>
	show ? (
		<span
			title='Saved while the server runs. Applies on the next start.'
			className={cn(
				'inline-flex items-center gap-1 rounded-full bg-amber-500/15 px-2 py-0.5 text-xs font-medium text-amber-700 dark:text-amber-400',
				className,
			)}>
			<Clock className='size-3' />
			Pending
		</span>
	) : null;

/** The sidebar's mark for a section with pending changes. */
export const PendingDot: React.FC = () => (
	<span
		role='img'
		aria-label='Has pending changes'
		title='Has changes that apply on the next start'
		className='ml-auto size-2 shrink-0 self-center rounded-full bg-amber-500'
	/>
);
