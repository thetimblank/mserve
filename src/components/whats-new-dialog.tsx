import React from 'react';
import { isTauri } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { ReleaseNotes } from '@/components/release-notes';
import { Button } from '@/components/ui/button';
import {
	Dialog,
	DialogContent,
	DialogDescription,
	DialogFooter,
	DialogHeader,
	DialogTitle,
} from '@/components/ui/dialog';
import { useUser } from '@/data/user';
import { readStoredJson, writeStoredString } from '@/lib/local-storage';
import { compareReleaseVersions, getReleaseNotesBetween, type VersionNotes } from '@/lib/release-notes';

/** The newest version this install has run. */
export const LAST_SEEN_VERSION_KEY = 'mserve.last-seen-version.v1';
/** 3.7.0 and older didn't record a version, so an upgrade from them starts here. */
const LAST_UNRECORDED_VERSION = '3.7.0';

/**
 * "What's new", once, after an update. A fresh install is told apart by the welcome tour:
 * while it is still to be finished the user is new, so the version is only recorded.
 * Someone upgrading has finished it, including in 3.7.0, which stored no version.
 */
export const WhatsNewDialog: React.FC = () => {
	const { user, isReady } = useUser();
	const [version, setVersion] = React.useState<string | null>(null);
	const [unseen, setUnseen] = React.useState<VersionNotes[]>([]);

	React.useEffect(() => {
		if (!isTauri()) return;
		let mounted = true;
		getVersion()
			.then((value) => {
				if (mounted) setVersion(value);
			})
			.catch(() => {
				// Without a version there is nothing to compare; try again next launch.
			});
		return () => {
			mounted = false;
		};
	}, []);

	React.useEffect(() => {
		if (!isReady || !version) return;
		const stored = readStoredJson(LAST_SEEN_VERSION_KEY);
		const lastSeen = typeof stored === 'string' ? stored : null;
		if (lastSeen !== null && compareReleaseVersions(version, lastSeen) <= 0) return;
		// Recorded when shown rather than when closed, so it can never show twice.
		writeStoredString(LAST_SEEN_VERSION_KEY, JSON.stringify(version));
		if (user.onboarding_completed) {
			setUnseen(getReleaseNotesBetween(lastSeen ?? LAST_UNRECORDED_VERSION, version));
		}
	}, [isReady, version, user.onboarding_completed]);

	if (unseen.length === 0 || !user.onboarding_completed) return null;

	return (
		<Dialog open onOpenChange={(open) => !open && setUnseen([])}>
			<DialogContent className='flex max-h-[80vh] flex-col'>
				<DialogHeader>
					<DialogTitle>What's new in MSERVE {unseen[0].version}</DialogTitle>
					<DialogDescription>
						You can read this again under Settings &gt; Updates.
					</DialogDescription>
				</DialogHeader>
				<div
					className='min-h-0 space-y-4 overflow-y-auto rounded-md pr-1 outline-none focus-visible:ring-2 focus-visible:ring-ring/50'
					tabIndex={0}>
					{unseen.map((entry) => (
						<section key={entry.version} className='space-y-2'>
							{unseen.length > 1 && <h3 className='font-bold'>{entry.version}</h3>}
							<ReleaseNotes notes={entry.notes} />
						</section>
					))}
				</div>
				<DialogFooter>
					{/* Focused first, so the scrollable notes don't open with a focus ring. */}
					<Button autoFocus onClick={() => setUnseen([])}>
						Got it
					</Button>
				</DialogFooter>
			</DialogContent>
		</Dialog>
	);
};
