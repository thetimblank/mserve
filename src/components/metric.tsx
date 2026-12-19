import type { LucideIcon } from 'lucide-react';
import clsx from 'clsx';

/** An icon next to a monospace value (players, TPS, RAM...), truncating when narrow. */
export const Metric = ({
	icon: Icon,
	value,
	valueClassName,
}: {
	icon: LucideIcon;
	value: string;
	valueClassName?: string;
}) => (
	<span className='inline-flex min-w-0 items-center gap-1'>
		<Icon className='size-3 shrink-0' />
		<span className={clsx('truncate font-mono', valueClassName)}>{value}</span>
	</span>
);
