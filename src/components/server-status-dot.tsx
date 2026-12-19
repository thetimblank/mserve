import clsx from 'clsx';

import { SERVER_STATUS_META, type ServerStatus } from '@/data/servers';

/** A small colored dot with the status label, for compact status displays (network nodes and rows). */
export const StatusDot = ({ status, className }: { status: ServerStatus; className?: string }) => (
	<span className={clsx('inline-flex items-center gap-1.5 text-xs text-muted-foreground', className)}>
		<span className={clsx('size-2 shrink-0 rounded-full', SERVER_STATUS_META[status].dot)} />
		{SERVER_STATUS_META[status].label}
	</span>
);
