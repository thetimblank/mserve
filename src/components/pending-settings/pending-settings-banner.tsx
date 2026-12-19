import React from 'react';
import { Clock, RotateCcw, Trash } from 'lucide-react';
import { toast } from 'sonner';

import { Button } from '@/components/ui/button';
import { describePendingCount } from '@/lib/pending-settings';
import { getErrorMessage } from '@/lib/utils';

import { usePendingSettings } from './pending-settings-context';

type Props = {
	/** Restarts the server so the changes apply. Hidden when the server isn't running. */
	onRestart?: () => void;
	disabled?: boolean;
};

/** "N changes apply on the next start", over the Settings tab while anything is pending. */
export const PendingSettingsBanner: React.FC<Props> = ({ onRestart, disabled = false }) => {
	const { pending, discard } = usePendingSettings();
	const [isDiscarding, setIsDiscarding] = React.useState(false);

	if (pending.count < 1) return null;

	const handleDiscard = async () => {
		setIsDiscarding(true);
		try {
			await discard();
			toast.success('Pending changes discarded.');
		} catch (err) {
			toast.error(getErrorMessage(err, 'Could not discard the pending changes.'));
		} finally {
			setIsDiscarding(false);
		}
	};

	return (
		<div
			role='status'
			className='mb-4 flex flex-wrap items-center gap-3 rounded-md border-2 border-amber-500/40 bg-amber-500/10 px-4 py-3 text-sm text-amber-700 dark:text-amber-400'>
			<Clock className='size-4 shrink-0' />
			<p className='min-w-0 flex-1 font-medium'>{describePendingCount(pending.count)}.</p>
			{onRestart && (
				<Button size='sm' onClick={onRestart} disabled={disabled || isDiscarding}>
					<RotateCcw /> Restart now
				</Button>
			)}
			<Button
				size='sm'
				variant='destructive-secondary'
				onClick={() => void handleDiscard()}
				disabled={disabled || isDiscarding}>
				<Trash /> Discard
			</Button>
		</div>
	);
};
