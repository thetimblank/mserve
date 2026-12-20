import React from 'react';
import { Plus, Trash2 } from 'lucide-react';
import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Label } from '@/components/ui/label';
import {
	EVERY_MINUTES_RULE,
	MAX_TOYBOX_ENTRIES,
	newToyboxAnnouncement,
	type ServerToyboxSchedulesPatch,
	type ToyboxAnnouncement,
} from '@/lib/toybox/schedules';
import { ToyboxField, ToyboxMessageFields, ToyboxNumberField } from './toybox-schedule-fields';
import { useToyboxDraft } from './use-toybox-draft';

export const TOYBOX_CARD_CLASS = 'flex flex-col gap-3 rounded-xl border-2 bg-card p-4 dark:border-none dark:bg-secondary/40';

type Props = {
	announcements: readonly ToyboxAnnouncement[];
	save: (patch: ServerToyboxSchedulesPatch) => Promise<void>;
	version: string | null;
};

/**
 * Recurring announcements (the Messages section): a message every N minutes
 * while the server is online, optionally skipped while no one is on. Saved as
 * they change (auto-save), also while the server is offline.
 */
export const ToyboxAnnouncementsEditor: React.FC<Props> = ({ announcements, save, version }) => {
	const { draft, setDraft, status, flush, retry } = useToyboxDraft<readonly ToyboxAnnouncement[]>({
		initial: announcements,
		save: (next) => save({ announcements: next }),
		what: 'the announcements',
	});
	const update = (id: string, change: Partial<ToyboxAnnouncement>) =>
		setDraft((current) => current.map((entry) => (entry.id === id ? { ...entry, ...change } : entry)));

	return (
		<section aria-labelledby='toybox-announcements-title' className='flex flex-col gap-3' onBlur={flush}>
			<AutoSaveIndicator status={status} onRetry={() => void retry()} />
			<div className='flex flex-wrap items-end justify-between gap-3'>
				<div>
					<h3 id='toybox-announcements-title' className='text-base font-semibold'>
						Announcements
					</h3>
					<p className='text-sm text-muted-foreground'>
						Sent on repeat while the server is online, counted from when it came online.
					</p>
				</div>
				<Button
					variant='secondary'
					size='sm'
					disabled={draft.length >= MAX_TOYBOX_ENTRIES}
					onClick={() => setDraft((current) => [...current, newToyboxAnnouncement()])}>
					<Plus />
					Add announcement
				</Button>
			</div>
			{draft.length === 0 && <p className='text-sm text-muted-foreground'>No announcements yet.</p>}
			{draft.map((entry, index) => {
				const prefix = `toybox-announcement-${entry.id}`;
				return (
					<article key={entry.id} aria-label={`Announcement ${index + 1}`} className={TOYBOX_CARD_CLASS}>
						<ToyboxMessageFields
							idPrefix={prefix}
							message={entry.message}
							onChange={(message) => update(entry.id, { message })}
							version={version}
						/>
						<div className='flex flex-wrap items-end gap-x-6 gap-y-3'>
							<ToyboxField label='Every' htmlFor={`${prefix}-every`}>
								<ToyboxNumberField
									id={`${prefix}-every`}
									label='Every'
									value={entry.everyMinutes}
									rule={EVERY_MINUTES_RULE}
									unit='minutes'
									onChange={(everyMinutes) => update(entry.id, { everyMinutes })}
								/>
							</ToyboxField>
							<Label htmlFor={`${prefix}-players`} className='h-9 font-normal'>
								<Checkbox
									id={`${prefix}-players`}
									checked={entry.onlyWhenPlayersOnline}
									onCheckedChange={(checked) => update(entry.id, { onlyWhenPlayersOnline: checked === true })}
								/>
								Only when players are online
							</Label>
							<Label htmlFor={`${prefix}-enabled`} className='h-9 font-normal'>
								<Checkbox
									id={`${prefix}-enabled`}
									checked={entry.enabled}
									onCheckedChange={(checked) => update(entry.id, { enabled: checked === true })}
								/>
								On
							</Label>
							<Button
								variant='destructive-secondary'
								size='sm'
								className='ml-auto'
								aria-label={`Delete announcement ${index + 1}`}
								onClick={() => setDraft((current) => current.filter((other) => other.id !== entry.id))}>
								<Trash2 />
								Delete
							</Button>
						</div>
					</article>
				);
			})}
		</section>
	);
};
