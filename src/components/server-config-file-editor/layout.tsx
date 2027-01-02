import { Link } from 'react-router-dom';
import { Info, Loader, RefreshCcw } from 'lucide-react';

import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { Button } from '@/components/ui/button';
import { useExperience } from '@/data/user';
import type { AutoSaveStatus } from '@/hooks/use-auto-save';
import type { ManagedServerConfigFileDefinition } from '@/lib/server-config-files';

/** File actions above an editor. The file name is already the page title, the save status beside it. */
export const EditorHeader = ({
	status,
	onRetry,
	onReload,
	disabled,
	pending = false,
}: {
	status: AutoSaveStatus;
	/** Tries a failed save again. */
	onRetry?: () => void;
	onReload: () => Promise<void> | void;
	disabled: boolean;
	/** The file has changes saved while the server runs, applying on the next start. */
	pending?: boolean;
}) => (
	<div className='flex flex-wrap items-center justify-end gap-2'>
		<AutoSaveIndicator status={status} onRetry={onRetry} />
		<PendingBadge show={pending} />
		<Button type='button' variant='secondary' onClick={onReload} disabled={disabled}>
			<RefreshCcw />
			Reload
		</Button>
	</div>
);

const ExperienceSettingsLink = () => (
	<Link to='/settings#behavior' className='font-medium text-foreground underline underline-offset-4'>
		Advanced experience level
	</Link>
);

export const NetworkingDisclaimer = ({ definition }: { definition: ManagedServerConfigFileDefinition }) => {
	const { isAdvanced } = useExperience();
	if (!definition.networkingDisclaimer || !isAdvanced) return null;

	return (
		<div className='rounded-md border-2 border-warning bg-warning/10 font-semibold p-4 text-sm text-warning-foreground flex gap-3 items-center'>
			<Info className='text-warning-foreground size-8 shrink-0' />
			<div>
				Server networking is automatically managed by MSERVE. Values entered here override mserve's
				automatic networking (not recommended).
			</div>
		</div>
	);
};

export const AdvancedModeDisclaimer = () => {
	const { isAdvanced } = useExperience();
	if (isAdvanced) {
		return (
			<div className='rounded-md border-2 border-warning bg-warning/10 font-semibold p-4 text-sm text-warning-foreground flex gap-3 items-center'>
				<Info className='text-warning-foreground size-8 shrink-0' />
				<div>
					You are using the <ExperienceSettingsLink />. Certain properties that may be dangerous to
					modify are now shown.
				</div>
			</div>
		);
	}

	return (
		<div className='rounded-md border-2 bg-muted font-semibold p-4 text-sm text-foreground flex gap-3 items-center'>
			<Info className='text-foreground size-8 shrink-0' />
			<div>
				Certain properties are hidden. Switch to the <ExperienceSettingsLink /> to edit them (not
				recommended for inexperienced hosts).
			</div>
		</div>
	);
};

export const LoadingFileContents = () => (
	<div className='flex items-center gap-2 text-sm text-muted-foreground'>
		<Loader className='size-4 animate-spin' />
		<span>Loading file contents...</span>
	</div>
);

/**
 * Why the last change was not saved. It sticks to the bottom of the scroll area,
 * so it shows while a field far above it is being edited.
 */
export const EditorError = ({ message }: { message: string | null }) =>
	message ? (
		<p className='sticky bottom-4 z-10 rounded-md border-2 border-destructive bg-background p-3 text-sm font-medium text-destructive'>
			{message}
		</p>
	) : null;
