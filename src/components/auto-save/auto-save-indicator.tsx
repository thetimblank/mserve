/**
 * The quiet "Saving... / Saved / Not saved" line an auto-saving editor shows in
 * place of a Save button. Inside a settings page it goes next to the page title
 * (through `SettingsTitleSlotContext`); elsewhere it renders where it is placed.
 */
import React from 'react';
import { createPortal } from 'react-dom';
import { Check, CircleAlert, Loader2 } from 'lucide-react';

import type { AutoSaveStatus } from '@/hooks/use-auto-save';
import { cn } from '@/lib/utils';

/** The element next to the open settings page's title, or null outside a settings page. */
export const SettingsTitleSlotContext = React.createContext<HTMLElement | null>(null);

const LABELS: Record<Exclude<AutoSaveStatus, 'idle'>, string> = {
	saving: 'Saving...',
	saved: 'Saved',
	failed: 'Not saved',
};

export const AutoSaveIndicator: React.FC<{
	status: AutoSaveStatus;
	/** Offered after a failed save: tries it again as it is. */
	onRetry?: () => void;
	className?: string;
}> = ({ status, onRetry, className }) => {
	const slot = React.useContext(SettingsTitleSlotContext);
	if (status === 'idle') return null;

	const indicator = (
		<span
			role='status'
			data-testid='auto-save-status'
			className={cn(
				'inline-flex items-center gap-1.5 text-sm font-medium',
				status === 'failed' ? 'text-destructive' : 'text-muted-foreground',
				className,
			)}>
			{status === 'saving' && <Loader2 className='size-4 animate-spin' />}
			{status === 'saved' && <Check className='size-4' />}
			{status === 'failed' && <CircleAlert className='size-4' />}
			{LABELS[status]}
			{status === 'failed' && onRetry && (
				<button
					type='button'
					onClick={onRetry}
					className='cursor-pointer font-semibold underline underline-offset-4 hover:text-foreground'>
					Retry
				</button>
			)}
		</span>
	);

	return slot ? createPortal(indicator, slot) : indicator;
};
