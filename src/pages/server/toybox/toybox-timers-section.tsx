/**
 * The Timers & schedules section: the countdowns running now, the saved
 * countdown timers (started here or by a schedule) and the schedules. The
 * editors auto-save while the server is offline too; countdowns run only
 * while it is online, in the backend scheduler.
 */
import React from 'react';
import { Play, Plus, Square, Trash2 } from 'lucide-react';
import { toast } from 'sonner';
import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { BOSSBAR_VERSION, ACTIONBAR_VERSION, meetsMinVersion } from '@/lib/toybox/commands';
import {
	EVERY_HOURS_RULE,
	EVERY_MINUTES_RULE,
	MAX_TIMER_NAME_LENGTH,
	MAX_TOYBOX_ENTRIES,
	TIMER_DISPLAY_OPTIONS,
	TIMER_MINUTES_RULE,
	TIMER_SECONDS_RULE,
	cancelToyboxCountdown,
	formatCountdownClock,
	newToyboxSchedule,
	newToyboxTimer,
	resolveCountdownRemaining,
	startToyboxTimer,
	type ServerToyboxSchedulesPatch,
	type ToyboxCountdown,
	type ToyboxCustomButton,
	type ToyboxSchedule,
	type ToyboxScheduleWhen,
	type ToyboxTimer,
	type ToyboxTimerDisplay,
} from '@/lib/toybox/schedules';
import { getErrorMessage } from '@/lib/utils';
import { TOYBOX_CARD_CLASS } from './toybox-announcements-editor';
import {
	ToyboxActionFields,
	ToyboxColorSelect,
	ToyboxDurationField,
	ToyboxField,
	type ToyboxDurationUnit,
} from './toybox-schedule-fields';
import { useNow } from './use-toybox-schedules';
import { useToyboxDraft } from './use-toybox-draft';

const TIMER_UNITS: readonly ToyboxDurationUnit[] = [
	{ label: 'seconds', factor: 1, rule: TIMER_SECONDS_RULE },
	{ label: 'minutes', factor: 60, rule: TIMER_MINUTES_RULE },
];

const INTERVAL_UNITS: readonly ToyboxDurationUnit[] = [
	{ label: 'minutes', factor: 1, rule: EVERY_MINUTES_RULE },
	{ label: 'hours', factor: 60, rule: EVERY_HOURS_RULE },
];

/** Why a countdown shows another way on this version, else `null`. */
export const resolveTimerDisplayNote = (display: ToyboxTimerDisplay, version: string | null): string | null => {
	if (display === 'bossbar' && !meetsMinVersion(version, BOSSBAR_VERSION)) {
		return meetsMinVersion(version, ACTIONBAR_VERSION)
			? `Boss bars need Minecraft ${BOSSBAR_VERSION} or newer, so it shows in the action bar here.`
			: `Boss bars need Minecraft ${BOSSBAR_VERSION} or newer, so it shows in chat here.`;
	}
	if (display === 'actionbar' && !meetsMinVersion(version, ACTIONBAR_VERSION)) {
		return `The action bar needs Minecraft ${ACTIONBAR_VERSION} or newer, so it shows in chat here.`;
	}
	return null;
};

type Draft = { timers: readonly ToyboxTimer[]; schedules: readonly ToyboxSchedule[] };

type Props = {
	directory: string;
	timers: readonly ToyboxTimer[];
	schedules: readonly ToyboxSchedule[];
	/** For the "Run a custom button" action (edited in the Custom buttons section). */
	customButtons: readonly ToyboxCustomButton[];
	save: (patch: ServerToyboxSchedulesPatch) => Promise<void>;
	countdowns: readonly ToyboxCountdown[];
	onCountdownsChange: (countdowns: ToyboxCountdown[]) => void;
	/** Countdowns can start (the server is online and not busy). */
	canStart: boolean;
	version: string | null;
};

export const ToyboxTimersSection: React.FC<Props> = ({
	directory,
	timers,
	schedules,
	customButtons,
	save,
	countdowns,
	onCountdownsChange,
	canStart,
	version,
}) => {
	const { draft, setDraft, status, flush, retry } = useToyboxDraft<Draft>({
		initial: { timers, schedules },
		save: (next) => save({ timers: next.timers, schedules: next.schedules }),
		what: 'the timers and schedules',
	});
	const [busy, setBusy] = React.useState(false);

	const updateTimer = (id: string, change: Partial<ToyboxTimer>) =>
		setDraft((current) => ({
			...current,
			timers: current.timers.map((timer) => (timer.id === id ? { ...timer, ...change } : timer)),
		}));
	const updateSchedule = (id: string, change: Partial<ToyboxSchedule>) =>
		setDraft((current) => ({
			...current,
			schedules: current.schedules.map((entry) => (entry.id === id ? { ...entry, ...change } : entry)),
		}));

	const runCountdownCommand = async (work: () => Promise<ToyboxCountdown[]>, failure: string) => {
		setBusy(true);
		try {
			const next = await work();
			if (Array.isArray(next)) onCountdownsChange(next);
		} catch (err) {
			toast.error(getErrorMessage(err, failure));
		} finally {
			setBusy(false);
		}
	};

	return (
		<div className='flex flex-col gap-8' onBlur={flush}>
			<AutoSaveIndicator status={status} onRetry={() => void retry()} />
			<RunningCountdowns
				countdowns={countdowns}
				online={canStart}
				disabled={busy}
				onCancel={(id) =>
					void runCountdownCommand(() => cancelToyboxCountdown(directory, id), 'Could not cancel the countdown.')
				}
			/>

			<section aria-labelledby='toybox-timers-title' className='flex flex-col gap-3'>
				<div className='flex flex-wrap items-end justify-between gap-3'>
					<div>
						<h3 id='toybox-timers-title' className='text-base font-semibold'>
							Countdown timers
						</h3>
						<p className='text-sm text-muted-foreground'>
							Start one here or from a schedule. A countdown ends early if the server stops.
						</p>
					</div>
					<Button
						variant='secondary'
						size='sm'
						disabled={draft.timers.length >= MAX_TOYBOX_ENTRIES}
						onClick={() => setDraft((current) => ({ ...current, timers: [...current.timers, newToyboxTimer()] }))}>
						<Plus />
						Add timer
					</Button>
				</div>
				{draft.timers.length === 0 && <p className='text-sm text-muted-foreground'>No timers yet.</p>}
				{draft.timers.map((timer) => {
					const prefix = `toybox-timer-${timer.id}`;
					const label = timer.name.trim() || 'Timer';
					const note = resolveTimerDisplayNote(timer.display, version);
					return (
						<article key={timer.id} aria-label={`Timer ${label}`} className={TOYBOX_CARD_CLASS}>
							<div className='flex flex-wrap items-start gap-3'>
								<ToyboxField label='Name' htmlFor={`${prefix}-name`} className='min-w-40 flex-[2]'>
									<Input
										id={`${prefix}-name`}
										value={timer.name}
										maxLength={MAX_TIMER_NAME_LENGTH}
										placeholder='Event'
										onChange={(event) => updateTimer(timer.id, { name: event.target.value })}
									/>
								</ToyboxField>
								<ToyboxField label='Length' htmlFor={`${prefix}-length`}>
									<ToyboxDurationField
										id={`${prefix}-length`}
										label='Length'
										value={timer.seconds}
										units={TIMER_UNITS}
										onChange={(seconds) => updateTimer(timer.id, { seconds })}
									/>
								</ToyboxField>
								<ToyboxField label='Shows as' htmlFor={`${prefix}-display`} className='min-w-36 flex-1'>
									<Select
										value={timer.display}
										onValueChange={(display) => updateTimer(timer.id, { display: display as ToyboxTimerDisplay })}>
										<SelectTrigger id={`${prefix}-display`} aria-label={`${label} shows as`} className='w-full'>
											<SelectValue />
										</SelectTrigger>
										<SelectContent>
											{TIMER_DISPLAY_OPTIONS.map((option) => (
												<SelectItem key={option.value} value={option.value}>
													{option.label}
												</SelectItem>
											))}
										</SelectContent>
									</Select>
								</ToyboxField>
								<ToyboxField label='Color' htmlFor={`${prefix}-color`} className='min-w-32 flex-1'>
									<ToyboxColorSelect
										id={`${prefix}-color`}
										label={`${label} color`}
										value={timer.color}
										onChange={(color) => updateTimer(timer.id, { color })}
									/>
								</ToyboxField>
							</div>
							{note && <p className='text-xs text-muted-foreground'>{note}</p>}
							<ToyboxActionFields
								idPrefix={`${prefix}-end`}
								label='When it ends'
								action={timer.end}
								onChange={(end) => updateTimer(timer.id, { end })}
								customButtons={customButtons}
								version={version}
							/>
							<div className='flex flex-wrap items-center gap-2'>
								<Button
									variant='secondary'
									size='sm'
									disabled={!canStart || busy}
									onClick={() =>
										void runCountdownCommand(
											() => startToyboxTimer(directory, timer),
											`Could not start ${label}.`,
										)
									}>
									<Play />
									Start {label}
								</Button>
								<Button
									variant='destructive-secondary'
									size='sm'
									className='ml-auto'
									aria-label={`Delete timer ${label}`}
									onClick={() =>
										setDraft((current) => ({
											...current,
											timers: current.timers.filter((other) => other.id !== timer.id),
										}))
									}>
									<Trash2 />
									Delete
								</Button>
							</div>
						</article>
					);
				})}
			</section>

			<section aria-labelledby='toybox-schedules-title' className='flex flex-col gap-3'>
				<div className='flex flex-wrap items-end justify-between gap-3'>
					<div>
						<h3 id='toybox-schedules-title' className='text-base font-semibold'>
							Schedules
						</h3>
						<p className='text-sm text-muted-foreground'>
							Run while the server is online. Times of day use this computer's local time (daylight saving
							included); a time that passes while the server is offline or mserve is closed is skipped, not
							run later.
						</p>
					</div>
					<Button
						variant='secondary'
						size='sm'
						disabled={draft.schedules.length >= MAX_TOYBOX_ENTRIES}
						onClick={() =>
							setDraft((current) => ({ ...current, schedules: [...current.schedules, newToyboxSchedule()] }))
						}>
						<Plus />
						Add schedule
					</Button>
				</div>
				{draft.schedules.length === 0 && <p className='text-sm text-muted-foreground'>No schedules yet.</p>}
				{draft.schedules.map((entry, index) => {
					const prefix = `toybox-schedule-${entry.id}`;
					return (
						<article key={entry.id} aria-label={`Schedule ${index + 1}`} className={TOYBOX_CARD_CLASS}>
							<ScheduleWhenFields
								idPrefix={prefix}
								when={entry.when}
								onChange={(when) => updateSchedule(entry.id, { when })}
							/>
							<ToyboxActionFields
								idPrefix={`${prefix}-action`}
								label='Then'
								action={entry.action}
								onChange={(action) =>
									// A fun event with no one online is pointless: switching to one turns the condition on.
									updateSchedule(entry.id, {
										action,
										...(action.type === 'random-fun-event' && entry.action.type !== 'random-fun-event'
											? { onlyWhenPlayersOnline: true }
											: {}),
									})
								}
								timers={draft.timers}
								customButtons={customButtons}
								version={version}
							/>
							<div className='flex flex-wrap items-center gap-x-6 gap-y-2'>
								<Label htmlFor={`${prefix}-players`} className='font-normal'>
									<Checkbox
										id={`${prefix}-players`}
										checked={entry.onlyWhenPlayersOnline === true}
										onCheckedChange={(checked) =>
											updateSchedule(entry.id, { onlyWhenPlayersOnline: checked === true })
										}
									/>
									Only when players are online
								</Label>
								<Label htmlFor={`${prefix}-enabled`} className='font-normal'>
									<Checkbox
										id={`${prefix}-enabled`}
										checked={entry.enabled}
										onCheckedChange={(checked) => updateSchedule(entry.id, { enabled: checked === true })}
									/>
									On
								</Label>
								<Button
									variant='destructive-secondary'
									size='sm'
									className='ml-auto'
									aria-label={`Delete schedule ${index + 1}`}
									onClick={() =>
										setDraft((current) => ({
											...current,
											schedules: current.schedules.filter((other) => other.id !== entry.id),
										}))
									}>
									<Trash2 />
									Delete
								</Button>
							</div>
						</article>
					);
				})}
			</section>
		</div>
	);
};

const ScheduleWhenFields: React.FC<{
	idPrefix: string;
	when: ToyboxScheduleWhen;
	onChange: (when: ToyboxScheduleWhen) => void;
}> = ({ idPrefix, when, onChange }) => {
	// The time field reports an empty value while half typed: only a full time is kept.
	const [time, setTime] = React.useState(when.type === 'daily' ? when.time : '04:00');
	return (
		<div className='flex flex-wrap items-start gap-3'>
			<ToyboxField label='When' htmlFor={`${idPrefix}-when`} className='w-44'>
				<Select
					value={when.type}
					onValueChange={(type) =>
						onChange(type === 'daily' ? { type: 'daily', time: time || '04:00' } : { type: 'interval', everyMinutes: 360 })
					}>
					<SelectTrigger id={`${idPrefix}-when`} aria-label='When' className='w-full'>
						<SelectValue />
					</SelectTrigger>
					<SelectContent>
						<SelectItem value='daily'>Every day at</SelectItem>
						<SelectItem value='interval'>Every</SelectItem>
					</SelectContent>
				</Select>
			</ToyboxField>
			{when.type === 'daily' ? (
				<ToyboxField label='Time' htmlFor={`${idPrefix}-time`}>
					<Input
						id={`${idPrefix}-time`}
						type='time'
						value={time}
						aria-invalid={!/^\d{2}:\d{2}$/.test(time)}
						className='w-32'
						onChange={(event) => {
							setTime(event.target.value);
							if (/^\d{2}:\d{2}$/.test(event.target.value)) onChange({ type: 'daily', time: event.target.value });
						}}
					/>
				</ToyboxField>
			) : (
				<ToyboxField label='Repeat' htmlFor={`${idPrefix}-every`}>
					<ToyboxDurationField
						id={`${idPrefix}-every`}
						label='Repeat every'
						value={when.everyMinutes}
						units={INTERVAL_UNITS}
						onChange={(everyMinutes) => onChange({ type: 'interval', everyMinutes })}
					/>
				</ToyboxField>
			)}
		</div>
	);
};

const RunningCountdowns: React.FC<{
	countdowns: readonly ToyboxCountdown[];
	online: boolean;
	disabled: boolean;
	onCancel: (id: string) => void;
}> = ({ countdowns, online, disabled, onCancel }) => {
	// Re-renders every second; the time is read at each render, so a fresh event shows at once.
	useNow(countdowns.length > 0);
	const now = Date.now();
	return (
		<section aria-labelledby='toybox-running-title' className='flex flex-col gap-3'>
			<h3 id='toybox-running-title' className='text-base font-semibold'>
				Running now
			</h3>
			{countdowns.length === 0 ? (
				<p className='text-sm text-muted-foreground'>
					{online ? 'No countdown is running.' : 'Countdowns run while the server is online.'}
				</p>
			) : (
				<ul className='flex flex-col gap-2'>
					{countdowns.map((countdown) => {
						const remaining = resolveCountdownRemaining(countdown, now);
						const progress = countdown.totalSeconds > 0 ? remaining / countdown.totalSeconds : 0;
						return (
							<li key={countdown.id} className={TOYBOX_CARD_CLASS}>
								<div className='flex items-center gap-3'>
									<span className='min-w-0 flex-1 truncate text-sm font-semibold'>{countdown.name}</span>
									<span className='font-mono text-sm tabular-nums' aria-label={`${countdown.name} time left`}>
										{formatCountdownClock(remaining)}
									</span>
									<Button
										variant='destructive-secondary'
										size='sm'
										disabled={disabled}
										aria-label={`Cancel ${countdown.name}`}
										onClick={() => onCancel(countdown.id)}>
										<Square />
										Cancel
									</Button>
								</div>
								<div className='h-1.5 overflow-hidden rounded-full bg-secondary'>
									<div className='h-full rounded-full bg-primary' style={{ width: `${Math.round(progress * 100)}%` }} />
								</div>
							</li>
						);
					})}
				</ul>
			)}
		</section>
	);
};
