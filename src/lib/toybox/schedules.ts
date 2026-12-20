/**
 * The Toybox data the backend scheduler runs (`support/toybox_scheduler.rs`),
 * stored in `.mserve-toybox.json` next to the pins:
 *
 * - **Announcements**: a message every N minutes, optionally only while
 *   players are online (the Messages section).
 * - **Timers**: saved countdowns with a display and an end action, started
 *   by hand or by a schedule (Timers & schedules).
 * - **Schedules**: an action at a time of day or every N minutes.
 *
 * Read with `get_server_toybox_schedules`, saved with
 * `set_server_toybox_schedules` (each list whole). They are editable while
 * the server is offline; the scheduler runs them while it is online. The
 * actions are one tagged union, `ToyboxScheduledAction`: a new kind is a new
 * `type` (a random fun event, a custom button) without changing the others.
 * Ranges match the backend's checks in `support/toybox/schedules.rs`.
 *
 * - **Custom buttons** (`customButtons`, the Custom buttons section): the
 *   user's own buttons, run from the Toybox, the Overview (pinned) or a
 *   schedule (`./custom-buttons.ts`).
 */
import { invoke } from '@tauri-apps/api/core';
import type { NumberRule, TextColor } from './commands';
import { DEFAULT_RANDOM_FUN_EVENTS, type FunEvent } from './fun';

export type ToyboxMessageDisplay = 'chat' | 'title' | 'actionbar';

export type ToyboxMessage = {
	text: string;
	color: TextColor;
	display: ToyboxMessageDisplay;
};

export type ToyboxScheduledAction =
	| { type: 'message'; message: ToyboxMessage }
	/** A graceful restart; a schedule's warning counts down in chat first (a countdown's end ignores it). */
	| { type: 'restart'; warningMinutes: number }
	| { type: 'backup' }
	| { type: 'command'; command: string }
	/** Schedules only. */
	| { type: 'start-timer'; timerId: string }
	/** One of `events` (the ones the server's version has), picked at random each time. */
	| { type: 'random-fun-event'; events: FunEvent[] }
	/** A custom button with no player target, or one run for each online player. */
	| { type: 'custom-button'; buttonId: string };

export type ToyboxScheduledActionType = ToyboxScheduledAction['type'];

export type ToyboxAnnouncement = {
	id: string;
	enabled: boolean;
	message: ToyboxMessage;
	everyMinutes: number;
	onlyWhenPlayersOnline: boolean;
};

export type ToyboxTimerDisplay = 'bossbar' | 'actionbar' | 'chat';

export type ToyboxTimer = {
	id: string;
	name: string;
	seconds: number;
	display: ToyboxTimerDisplay;
	color: TextColor;
	/** Never `start-timer`. */
	end: ToyboxScheduledAction;
};

export type ToyboxScheduleWhen = { type: 'daily'; time: string } | { type: 'interval'; everyMinutes: number };

export type ToyboxSchedule = {
	id: string;
	enabled: boolean;
	when: ToyboxScheduleWhen;
	action: ToyboxScheduledAction;
	/** Skips a turn while the server is known to be empty (unset on schedules saved before it existed). */
	onlyWhenPlayersOnline?: boolean;
};

/** Who a custom button's commands are for: `{player}` in them becomes the name. */
export type ToyboxButtonTarget = 'none' | 'player' | 'each';

export type ToyboxCustomButton = {
	id: string;
	name: string;
	color: TextColor;
	/** Console commands, run in order (for each online player in turn with `each`). */
	commands: string[];
	target: ToyboxButtonTarget;
	/** Asks before it runs. */
	confirm: boolean;
};

export type ServerToyboxSchedules = {
	announcements: ToyboxAnnouncement[];
	timers: ToyboxTimer[];
	schedules: ToyboxSchedule[];
	customButtons: ToyboxCustomButton[];
	/** Entries a newer mserve wrote that this one can't show; they are kept. */
	unsupported: number;
};

export type ServerToyboxSchedulesPatch = Partial<{
	announcements: readonly ToyboxAnnouncement[];
	timers: readonly ToyboxTimer[];
	schedules: readonly ToyboxSchedule[];
	customButtons: readonly ToyboxCustomButton[];
}>;

/** A running countdown (`toybox-timer-state`, `get_toybox_countdowns`). */
export type ToyboxCountdown = {
	id: string;
	name: string;
	/** The saved timer it came from; `null` for a restart warning. */
	timerId: string | null;
	display: ToyboxTimerDisplay;
	color: TextColor;
	totalSeconds: number;
	remainingSeconds: number;
	/** Unix milliseconds. */
	endsAt: number;
};

export type ToyboxTimerStateEvent = { directory: string; countdowns: ToyboxCountdown[] };

export const TOYBOX_TIMER_STATE_EVENT = 'toybox-timer-state';

export const getServerToyboxSchedules = (directory: string) =>
	invoke<ServerToyboxSchedules>('get_server_toybox_schedules', { directory });

export const setServerToyboxSchedules = (directory: string, patch: ServerToyboxSchedulesPatch) =>
	invoke<ServerToyboxSchedules>('set_server_toybox_schedules', { directory, patch });

export const startToyboxTimer = (directory: string, timer: ToyboxTimer) =>
	invoke<ToyboxCountdown[]>('start_toybox_timer', { directory, timer });

export const cancelToyboxCountdown = (directory: string, id: string) =>
	invoke<ToyboxCountdown[]>('cancel_toybox_countdown', { directory, id });

export const getToyboxCountdowns = (directory: string) =>
	invoke<ToyboxCountdown[]>('get_toybox_countdowns', { directory });

// ---- Limits (the backend checks the same) ----

export const MAX_TOYBOX_ENTRIES = 50;
export const MAX_TIMER_NAME_LENGTH = 64;
export const MAX_CUSTOM_COMMAND_LENGTH = 1000;
/** Every 1 minute up to once a week. */
export const EVERY_MINUTES_RULE: NumberRule = { min: 1, max: 7 * 24 * 60, integer: true };
export const EVERY_HOURS_RULE: NumberRule = { min: 1, max: 7 * 24, integer: true };
export const TIMER_SECONDS_RULE: NumberRule = { min: 5, max: 24 * 60 * 60, integer: true };
export const TIMER_MINUTES_RULE: NumberRule = { min: 1, max: 24 * 60, integer: true };
export const RESTART_WARNING_RULE: NumberRule = { min: 0, max: 60, integer: true };
export const MAX_BUTTON_NAME_LENGTH = 64;
export const MAX_BUTTON_COMMANDS = 10;

// ---- New entries ----

/** A stable id for a new entry (letters, digits and `-`, as the backend takes). */
export const createToyboxId = (): string =>
	`${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 10)}`;

export const newToyboxMessage = (): ToyboxMessage => ({ text: '', color: 'gold', display: 'chat' });

export const newToyboxAnnouncement = (): ToyboxAnnouncement => ({
	id: createToyboxId(),
	enabled: true,
	message: newToyboxMessage(),
	everyMinutes: 30,
	onlyWhenPlayersOnline: true,
});

export const newToyboxTimer = (): ToyboxTimer => ({
	id: createToyboxId(),
	name: 'Event',
	seconds: 300,
	display: 'bossbar',
	color: 'gold',
	end: { type: 'message', message: { text: 'Go!', color: 'gold', display: 'title' } },
});

/** The schedule the spec starts from: restart daily at 04:00 with a 5 minute warning. */
export const newToyboxSchedule = (): ToyboxSchedule => ({
	id: createToyboxId(),
	enabled: true,
	when: { type: 'daily', time: '04:00' },
	action: { type: 'restart', warningMinutes: 5 },
	onlyWhenPlayersOnline: false,
});

export const newToyboxCustomButton = (): ToyboxCustomButton => ({
	id: createToyboxId(),
	name: 'My button',
	color: 'aqua',
	commands: [''],
	target: 'none',
	confirm: false,
});

/** True for a button a schedule or a countdown's end can run: it needs no one to pick a player. */
export const isSchedulableButton = (button: ToyboxCustomButton): boolean => button.target !== 'player';

/** The action of `type` with fresh values, keeping a message or command already typed when it can. */
export const switchToyboxActionType = (
	current: ToyboxScheduledAction,
	type: ToyboxScheduledActionType,
	timers: readonly ToyboxTimer[],
	customButtons: readonly ToyboxCustomButton[] = [],
): ToyboxScheduledAction => {
	if (current.type === type) return current;
	switch (type) {
		case 'message':
			return { type, message: newToyboxMessage() };
		case 'restart':
			return { type, warningMinutes: 5 };
		case 'backup':
			return { type };
		case 'command':
			return { type, command: '' };
		case 'start-timer':
			return { type, timerId: timers[0]?.id ?? '' };
		case 'random-fun-event':
			return { type, events: [...DEFAULT_RANDOM_FUN_EVENTS] };
		case 'custom-button':
			return { type, buttonId: customButtons.find(isSchedulableButton)?.id ?? '' };
	}
};

// ---- Wording ----

export const TIMER_DISPLAY_OPTIONS: readonly { value: ToyboxTimerDisplay; label: string }[] = [
	{ value: 'bossbar', label: 'Boss bar' },
	{ value: 'actionbar', label: 'Action bar' },
	{ value: 'chat', label: 'Chat at milestones' },
];

export const MESSAGE_DISPLAY_OPTIONS: readonly { value: ToyboxMessageDisplay; label: string }[] = [
	{ value: 'chat', label: 'Chat' },
	{ value: 'title', label: 'Title' },
	{ value: 'actionbar', label: 'Action bar' },
];

export const ACTION_TYPE_LABELS: Record<ToyboxScheduledActionType, string> = {
	message: 'Send a message',
	restart: 'Restart the server',
	backup: 'Back up the server',
	command: 'Run a command',
	'start-timer': 'Start a timer',
	'random-fun-event': 'Random fun event',
	'custom-button': 'Run a custom button',
};

export const BUTTON_TARGET_OPTIONS: readonly { value: ToyboxButtonTarget; label: string }[] = [
	{ value: 'none', label: 'No player' },
	{ value: 'player', label: 'A player you pick' },
	{ value: 'each', label: 'Each online player' },
];

/** "4:59", "1:02:03". */
export const formatCountdownClock = (seconds: number): string => {
	const total = Math.max(0, Math.ceil(seconds));
	const hours = Math.floor(total / 3600);
	const minutes = Math.floor((total % 3600) / 60);
	const secs = String(total % 60).padStart(2, '0');
	return hours > 0 ? `${hours}:${String(minutes).padStart(2, '0')}:${secs}` : `${minutes}:${secs}`;
};

/** Seconds left in a countdown at `now` (Unix ms). */
export const resolveCountdownRemaining = (countdown: ToyboxCountdown, now: number): number =>
	Math.max(0, Math.ceil((countdown.endsAt - now) / 1000));
