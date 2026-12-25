/**
 * The fields the Toybox's announcement, timer and schedule editors share: a
 * color picker, a number field that only reports valid numbers, a length with
 * a unit, a message (text, color, where it shows) and a scheduled action.
 */
import React from 'react';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import {
	ACTIONBAR_VERSION,
	BROADCAST_MAX_LENGTH,
	TEXT_COLORS,
	TEXT_COLOR_HEX,
	TITLE_VERSION,
	isTextColor,
	meetsMinVersion,
	parseToyboxNumber,
	type NumberRule,
	type TextColor,
} from '@/lib/toybox/commands';
import { resolveCustomButtonLabel } from '@/lib/toybox/custom-buttons';
import { FUN_EVENTS, FUN_EVENT_LABELS, FUN_VERSION, type FunEvent } from '@/lib/toybox/fun';
import {
	ACTION_TYPE_LABELS,
	MAX_CUSTOM_COMMAND_LENGTH,
	MESSAGE_DISPLAY_OPTIONS,
	RESTART_WARNING_RULE,
	isSchedulableButton,
	switchToyboxActionType,
	type ToyboxCustomButton,
	type ToyboxMessage,
	type ToyboxMessageDisplay,
	type ToyboxScheduledAction,
	type ToyboxScheduledActionType,
	type ToyboxTimer,
} from '@/lib/toybox/schedules';
import { cn } from '@/lib/utils';

/** A labeled field in an editor row. */
export const ToyboxField: React.FC<{
	label: string;
	htmlFor: string;
	className?: string;
	children: React.ReactNode;
}> = ({ label, htmlFor, className, children }) => (
	<div className={cn('flex min-w-0 flex-col gap-1.5', className)}>
		<Label htmlFor={htmlFor} className='text-xs font-normal text-muted-foreground'>
			{label}
		</Label>
		{children}
	</div>
);

export const ToyboxColorSelect: React.FC<{
	id: string;
	label: string;
	value: TextColor;
	onChange: (value: TextColor) => void;
}> = ({ id, label, value, onChange }) => (
	<Select value={value} onValueChange={(next) => isTextColor(next) && onChange(next)}>
		<SelectTrigger id={id} aria-label={label} className='w-full'>
			<SelectValue />
		</SelectTrigger>
		<SelectContent>
			{TEXT_COLORS.map((color) => (
				<SelectItem key={color.value} value={color.value}>
					<span
						aria-hidden
						className='size-3 shrink-0 rounded-full border-2'
						style={{ backgroundColor: TEXT_COLOR_HEX[color.value] }}
					/>
					{color.label}
				</SelectItem>
			))}
		</SelectContent>
	</Select>
);

type NumberFieldProps = {
	id: string;
	label: string;
	value: number;
	rule: NumberRule;
	onChange: (value: number) => void;
	unit?: string;
	className?: string;
};

/**
 * A whole-number field. What is typed stays as typed; only a value inside
 * `rule` reaches `onChange` (anything else is marked invalid and not saved).
 */
export const ToyboxNumberField: React.FC<NumberFieldProps> = ({ id, label, value, rule, onChange, unit, className }) => {
	const [text, setText] = React.useState(String(value));
	// Follow a value changed from outside (a unit switch), not our own.
	React.useEffect(() => {
		setText((current) => (parseToyboxNumber(current, rule) === value ? current : String(value)));
	}, [value, rule]);
	const valid = parseToyboxNumber(text, rule) !== null;
	return (
		<div className={cn('flex flex-col gap-1', className)}>
			<div className='flex items-center gap-2'>
				<Input
					id={id}
					aria-label={label}
					inputMode='numeric'
					value={text}
					aria-invalid={!valid}
					className='w-24'
					onChange={(event) => {
						setText(event.target.value);
						const parsed = parseToyboxNumber(event.target.value, rule);
						if (parsed !== null) onChange(parsed);
					}}
				/>
				{unit && <span className='shrink-0 text-xs text-muted-foreground'>{unit}</span>}
			</div>
			{!valid && (
				<p className='text-xs text-muted-foreground'>
					A whole number from {rule.min} to {rule.max}.
				</p>
			)}
		</div>
	);
};

export type ToyboxDurationUnit = { label: string; factor: number; rule: NumberRule };

/** A length stored in its smallest unit (seconds, minutes), typed in the unit picked next to it. */
export const ToyboxDurationField: React.FC<{
	id: string;
	label: string;
	value: number;
	units: readonly ToyboxDurationUnit[];
	onChange: (value: number) => void;
}> = ({ id, label, value, units, onChange }) => {
	const [unitIndex, setUnitIndex] = React.useState(() => {
		const index = [...units].reverse().findIndex((unit) => value % unit.factor === 0 && value / unit.factor >= unit.rule.min);
		return index === -1 ? 0 : units.length - 1 - index;
	});
	const unit = units[unitIndex];
	const shown = Math.max(unit.rule.min, Math.min(unit.rule.max, Math.round(value / unit.factor)));
	return (
		<div className='flex items-start gap-2'>
			<ToyboxNumberField
				id={id}
				label={label}
				value={shown}
				rule={unit.rule}
				onChange={(next) => onChange(next * unit.factor)}
			/>
			<Select
				value={String(unitIndex)}
				onValueChange={(next) => {
					const index = Number(next);
					const nextUnit = units[index];
					setUnitIndex(index);
					const amount = Math.max(nextUnit.rule.min, Math.min(nextUnit.rule.max, Math.round(value / nextUnit.factor)));
					onChange(amount * nextUnit.factor);
				}}>
				<SelectTrigger aria-label={`${label} unit`} className='w-28'>
					<SelectValue />
				</SelectTrigger>
				<SelectContent>
					{units.map((entry, index) => (
						<SelectItem key={entry.label} value={String(index)}>
							{entry.label}
						</SelectItem>
					))}
				</SelectContent>
			</Select>
		</div>
	);
};

const DISPLAY_VERSIONS: Partial<Record<ToyboxMessageDisplay, string>> = {
	title: TITLE_VERSION,
	actionbar: ACTIONBAR_VERSION,
};

/** Why a display falls back to chat on this version, else `null`. */
export const resolveMessageDisplayNote = (display: ToyboxMessageDisplay, version: string | null): string | null => {
	const min = DISPLAY_VERSIONS[display];
	return min && !meetsMinVersion(version, min) ? `Needs Minecraft ${min} or newer, so it shows in chat here.` : null;
};

export const ToyboxMessageFields: React.FC<{
	idPrefix: string;
	message: ToyboxMessage;
	onChange: (message: ToyboxMessage) => void;
	version: string | null;
	textLabel?: string;
}> = ({ idPrefix, message, onChange, version, textLabel = 'Message' }) => {
	const note = resolveMessageDisplayNote(message.display, version);
	return (
		<div className='flex flex-col gap-2'>
			<div className='flex flex-wrap gap-3'>
				<ToyboxField label={textLabel} htmlFor={`${idPrefix}-text`} className='min-w-48 flex-[3]'>
					<Input
						id={`${idPrefix}-text`}
						value={message.text}
						maxLength={BROADCAST_MAX_LENGTH}
						placeholder='Message everyone'
						onChange={(event) => onChange({ ...message, text: event.target.value })}
					/>
				</ToyboxField>
				<ToyboxField label='Color' htmlFor={`${idPrefix}-color`} className='min-w-32 flex-1'>
					<ToyboxColorSelect
						id={`${idPrefix}-color`}
						label={`${textLabel} color`}
						value={message.color}
						onChange={(color) => onChange({ ...message, color })}
					/>
				</ToyboxField>
				<ToyboxField label='Shows as' htmlFor={`${idPrefix}-display`} className='min-w-32 flex-1'>
					<Select
						value={message.display}
						onValueChange={(display) => onChange({ ...message, display: display as ToyboxMessageDisplay })}>
						<SelectTrigger id={`${idPrefix}-display`} aria-label={`${textLabel} shows as`} className='w-full'>
							<SelectValue />
						</SelectTrigger>
						<SelectContent>
							{MESSAGE_DISPLAY_OPTIONS.map((option) => (
								<SelectItem key={option.value} value={option.value}>
									{option.label}
								</SelectItem>
							))}
						</SelectContent>
					</Select>
				</ToyboxField>
			</div>
			{note && <p className='text-xs text-muted-foreground'>{note}</p>}
		</div>
	);
};

type ActionFieldsProps = {
	idPrefix: string;
	label: string;
	action: ToyboxScheduledAction;
	onChange: (action: ToyboxScheduledAction) => void;
	/** The saved timers, for "Start a timer" (schedules only; a timer's end can't start one). */
	timers?: readonly ToyboxTimer[];
	/** The saved custom buttons, for "Run a custom button" (the ones that need no picked player). */
	customButtons?: readonly ToyboxCustomButton[];
	version: string | null;
};

/** What a schedule runs or a countdown does at zero, and the fields that action takes. */
export const ToyboxActionFields: React.FC<ActionFieldsProps> = ({
	idPrefix,
	label,
	action,
	onChange,
	timers,
	customButtons = [],
	version,
}) => {
	// "Start a timer" is for schedules, once there is a timer to start.
	const canStartTimer = timers !== undefined && (timers.length > 0 || action.type === 'start-timer');
	const runnable = customButtons.filter(isSchedulableButton);
	const canRunButton = runnable.length > 0 || action.type === 'custom-button';
	const types = (Object.keys(ACTION_TYPE_LABELS) as ToyboxScheduledActionType[]).filter(
		(type) => (type !== 'start-timer' || canStartTimer) && (type !== 'custom-button' || canRunButton),
	);
	return (
		<div className='flex flex-col gap-3'>
			<ToyboxField label={label} htmlFor={`${idPrefix}-type`} className='max-w-64'>
				<Select
					value={action.type}
					onValueChange={(type) =>
						onChange(switchToyboxActionType(action, type as ToyboxScheduledActionType, timers ?? [], customButtons))
					}>
					<SelectTrigger id={`${idPrefix}-type`} aria-label={label} className='w-full'>
						<SelectValue />
					</SelectTrigger>
					<SelectContent>
						{types.map((type) => (
							<SelectItem key={type} value={type}>
								{ACTION_TYPE_LABELS[type]}
							</SelectItem>
						))}
					</SelectContent>
				</Select>
			</ToyboxField>
			{action.type === 'message' && (
				<ToyboxMessageFields
					idPrefix={`${idPrefix}-message`}
					message={action.message}
					onChange={(message) => onChange({ ...action, message })}
					version={version}
				/>
			)}
			{action.type === 'restart' && timers !== undefined && (
				<ToyboxField label='Warn players first' htmlFor={`${idPrefix}-warning`}>
					<ToyboxNumberField
						id={`${idPrefix}-warning`}
						label='Warn players first'
						value={action.warningMinutes}
						rule={RESTART_WARNING_RULE}
						unit='minutes (0 restarts at once)'
						onChange={(warningMinutes) => onChange({ ...action, warningMinutes })}
					/>
				</ToyboxField>
			)}
			{action.type === 'restart' && timers === undefined && (
				<p className='text-xs text-muted-foreground'>The countdown is the players' warning.</p>
			)}
			{action.type === 'backup' && (
				<p className='text-xs text-muted-foreground'>
					Uses the backup settings of this server, like an automatic backup.
				</p>
			)}
			{action.type === 'command' && (
				<ToyboxField label='Command' htmlFor={`${idPrefix}-command`}>
					<Input
						id={`${idPrefix}-command`}
						value={action.command}
						maxLength={MAX_CUSTOM_COMMAND_LENGTH}
						placeholder='save-all'
						autoComplete='off'
						spellCheck={false}
						className='font-mono'
						onChange={(event) => onChange({ ...action, command: event.target.value })}
					/>
				</ToyboxField>
			)}
			{action.type === 'start-timer' && (
				<ToyboxField label='Timer' htmlFor={`${idPrefix}-timer`} className='max-w-64'>
					{timers && timers.length > 0 ? (
						<Select value={action.timerId} onValueChange={(timerId) => onChange({ ...action, timerId })}>
							<SelectTrigger id={`${idPrefix}-timer`} aria-label='Timer to start' className='w-full'>
								<SelectValue placeholder='Pick a timer' />
							</SelectTrigger>
							<SelectContent>
								{timers.map((timer) => (
									<SelectItem key={timer.id} value={timer.id}>
										{timer.name.trim() || 'Timer'}
									</SelectItem>
								))}
							</SelectContent>
						</Select>
					) : (
						<p id={`${idPrefix}-timer`} className='text-xs text-muted-foreground'>
							Add a countdown timer above first.
						</p>
					)}
				</ToyboxField>
			)}
			{action.type === 'random-fun-event' && (
				<FunEventFields
					idPrefix={idPrefix}
					events={action.events}
					onChange={(events) => onChange({ ...action, events })}
					version={version}
				/>
			)}
			{action.type === 'custom-button' && (
				<CustomButtonField
					idPrefix={idPrefix}
					buttonId={action.buttonId}
					buttons={runnable}
					onChange={(buttonId) => onChange({ ...action, buttonId })}
				/>
			)}
		</div>
	);
};

/** The fun events a random fun event picks from; at least one stays on. */
const FunEventFields: React.FC<{
	idPrefix: string;
	events: readonly FunEvent[];
	onChange: (events: FunEvent[]) => void;
	version: string | null;
}> = ({ idPrefix, events, onChange, version }) => (
	<fieldset className='flex flex-col gap-2'>
		<legend className='mb-1.5 text-xs text-muted-foreground'>Picks one at random from</legend>
		<div className='flex flex-wrap gap-x-5 gap-y-2'>
			{FUN_EVENTS.map((event) => {
				const checked = events.includes(event);
				return (
					<Label key={event} htmlFor={`${idPrefix}-fun-${event}`} className='font-normal'>
						<Checkbox
							id={`${idPrefix}-fun-${event}`}
							checked={checked}
							disabled={checked && events.length === 1}
							onCheckedChange={(next) =>
								onChange(next === true ? FUN_EVENTS.filter((other) => other === event || events.includes(other)) : events.filter((other) => other !== event))
							}
						/>
						{FUN_EVENT_LABELS[event]}
					</Label>
				);
			})}
		</div>
		<p className='text-xs text-muted-foreground'>
			{meetsMinVersion(version, FUN_VERSION)
				? 'A lightning storm can start fires, and a random teleport moves everyone far from where they were.'
				: `Fun events need Minecraft ${FUN_VERSION} or newer, so nothing runs on this server.`}
		</p>
	</fieldset>
);

/** The custom button to run: one that needs no picked player. */
const CustomButtonField: React.FC<{
	idPrefix: string;
	buttonId: string;
	buttons: readonly ToyboxCustomButton[];
	onChange: (buttonId: string) => void;
}> = ({ idPrefix, buttonId, buttons, onChange }) => {
	const known = buttons.some((button) => button.id === buttonId);
	return (
		<ToyboxField label='Button' htmlFor={`${idPrefix}-button`} className='max-w-64'>
			{buttons.length > 0 ? (
				<Select value={known ? buttonId : ''} onValueChange={onChange}>
					<SelectTrigger id={`${idPrefix}-button`} aria-label='Button to run' className='w-full'>
						<SelectValue placeholder='Pick a button' />
					</SelectTrigger>
					<SelectContent>
						{buttons.map((button) => (
							<SelectItem key={button.id} value={button.id}>
								{resolveCustomButtonLabel(button)}
							</SelectItem>
						))}
					</SelectContent>
				</Select>
			) : null}
			{!known && (
				<p id={buttons.length > 0 ? undefined : `${idPrefix}-button`} className='text-xs text-muted-foreground'>
					{buttons.length > 0
						? 'Pick a button. Buttons for a player you pick need someone to pick, so they are not listed.'
						: 'Add a custom button that runs with no player, or for each online player, first.'}
				</p>
			)}
		</ToyboxField>
	);
};
