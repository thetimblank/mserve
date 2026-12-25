import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { TriangleAlert } from 'lucide-react';
import { useServers } from '@/data/servers';
import { useUser } from '@/data/user';
import {
	AlertDialog,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { Button } from '@/components/ui/button';
import { Spinner } from '@/components/ui/spinner';

type AppCloseRequestedPayload = {
	runningServerDirectories: string[];
};

/** What the backend's quit is still waiting for, as server directories. */
type AppQuitProgress = {
	/** The servers are stopping so that an update can be installed. */
	forUpdate?: boolean;
	stopping: string[];
	finishing: string[];
};

/** So a double click on "Stop All & Shut Down" can't land on "Force quit now". */
const FORCE_QUIT_ARM_MS = 1500;

const directoryKey = (directory: string) => directory.trim().replace(/\\/g, '/').toLowerCase();

export const CloseWarningDialog: React.FC = () => {
	const { servers } = useServers();
	const { user } = useUser();
	const suppressRef = React.useRef(user.suppress_close_warning);
	suppressRef.current = user.suppress_close_warning;

	/** The running servers the warning asks about, while it does. */
	const [warnAbout, setWarnAbout] = React.useState<string[] | null>(null);
	/** Set once mserve is closing: there is no way back from here. */
	const [progress, setProgress] = React.useState<AppQuitProgress | null>(null);
	const [canForce, setCanForce] = React.useState(false);
	const [isForcing, setIsForcing] = React.useState(false);
	const isQuitting = progress !== null;

	/**
	 * Closes mserve: the backend stops the servers, waits for them and exits. With
	 * servers running the waiting view shows at once, and it shows if the backend
	 * refuses, so "Force quit now" never depends on an answer.
	 */
	const close = React.useCallback((running: string[]) => {
		const waiting = () => setProgress((current) => current ?? { stopping: running, finishing: [] });
		if (running.length > 0) waiting();
		invoke('confirm_close').catch(waiting);
	}, []);

	React.useEffect(() => {
		let active = true;
		const unlisteners: (() => void)[] = [];
		const subscribe = <T,>(event: string, handle: (payload: T) => void) => {
			listen<T>(event, (received) => {
				if (active) handle(received.payload);
			})
				.then((unlisten) => {
					if (active) unlisteners.push(unlisten);
					else unlisten();
				})
				.catch(() => {});
		};

		subscribe<AppCloseRequestedPayload>('app-close-requested', ({ runningServerDirectories }) => {
			// With the warning off, running servers are still stopped properly.
			if (runningServerDirectories.length === 0 || suppressRef.current) {
				close(runningServerDirectories);
				return;
			}
			setWarnAbout(runningServerDirectories);
		});
		// Also sent to a window reopened from the tray while mserve is closing.
		subscribe<AppQuitProgress>('app-quit-progress', setProgress);
		// The update didn't install: mserve carries on.
		subscribe<null>('app-quit-cancelled', () => {
			setProgress(null);
			setCanForce(false);
			setIsForcing(false);
		});

		return () => {
			active = false;
			for (const unlisten of unlisteners) unlisten();
		};
	}, [close]);

	React.useEffect(() => {
		if (!isQuitting) return;
		const timer = window.setTimeout(() => setCanForce(true), FORCE_QUIT_ARM_MS);
		return () => window.clearTimeout(timer);
	}, [isQuitting]);

	const describe = (directory: string) => {
		const key = directoryKey(directory);
		const server = servers.find((s) => directoryKey(s.directory) === key);
		return server?.name ?? directory.split(/[/\\]/).filter(Boolean).pop() ?? directory;
	};

	const handleForceQuit = () => {
		setIsForcing(true);
		invoke('force_quit').catch(() => setIsForcing(false));
	};

	const forUpdate = progress?.forUpdate ?? false;
	const plural = (warnAbout?.length ?? 0) !== 1;
	const rows = progress
		? [
				...progress.stopping.map((directory) => ({ directory, status: 'Saving and stopping' })),
				...progress.finishing.map((directory) => ({ directory, status: 'Finishing a backup or restore' })),
			]
		: (warnAbout ?? []).map((directory) => ({ directory, status: null }));
	const installing = forUpdate && rows.length === 0;

	let quittingTitle = 'Closing MSERVE';
	let quittingText =
		'MSERVE closes by itself once your servers have saved and stopped. A server that is still running after 5 minutes is force quit.';
	if (forUpdate) {
		quittingTitle = 'Installing the update';
		quittingText = installing
			? 'Your servers have stopped. MSERVE closes while the update installs.'
			: 'The update installs once your servers have saved and stopped. A server that is still running after 5 minutes is force quit.';
	}

	return (
		<AlertDialog
			open={isQuitting || warnAbout !== null}
			onOpenChange={(isOpen) => {
				if (!isOpen) setWarnAbout(null);
			}}>
			<AlertDialogContent
				// Closing can't be cancelled once the servers have been told to stop.
				onEscapeKeyDown={(event) => {
					if (isQuitting) event.preventDefault();
				}}>
				<AlertDialogHeader>
					<AlertDialogTitle className='flex items-center gap-2'>
						{isQuitting ? (
							quittingTitle
						) : (
							<>
								<TriangleAlert className='w-5 h-5 text-amber-500 shrink-0' />
								{plural ? 'Servers are' : 'A server is'} still running
							</>
						)}
					</AlertDialogTitle>
					<AlertDialogDescription>
						{isQuitting
							? quittingText
							: `MSERVE will stop your running server${plural ? 's' : ''} so the world and player data are saved, then close. Players will be disconnected.`}
					</AlertDialogDescription>
				</AlertDialogHeader>

				{rows.length > 0 && (
					<ul className='max-h-60 space-y-1.5 overflow-y-auto py-1'>
						{rows.map(({ directory, status }) => (
							<li key={directory} className='flex items-center gap-2.5 text-sm'>
								{status ? (
									<Spinner className='text-muted-foreground shrink-0' />
								) : (
									<span className='w-2 h-2 rounded-full bg-green-500 shrink-0' />
								)}
								<span className='font-medium truncate'>{describe(directory)}</span>
								{status && <span className='ml-auto text-muted-foreground shrink-0'>{status}</span>}
							</li>
						))}
					</ul>
				)}

				{installing ? null : isQuitting ? (
					<AlertDialogFooter className='sm:items-center sm:justify-between'>
						<p className='text-sm text-muted-foreground'>
							{progress?.finishing.length
								? 'Forcing it loses unsaved progress and can leave a restore half done.'
								: 'Forcing it loses unsaved progress.'}
						</p>
						<Button variant='destructive' onClick={handleForceQuit} disabled={!canForce || isForcing}>
							{forUpdate ? 'Force stop now' : 'Force quit now'}
						</Button>
					</AlertDialogFooter>
				) : (
					<AlertDialogFooter>
						<Button variant='secondary' onClick={() => setWarnAbout(null)}>
							Cancel
						</Button>
						<Button variant='destructive' onClick={() => close(warnAbout ?? [])}>
							Stop All & Shut Down
						</Button>
					</AlertDialogFooter>
				)}
			</AlertDialogContent>
		</AlertDialog>
	);
};
