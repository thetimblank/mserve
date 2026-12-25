/**
 * The controls inside a Toybox card or the Overview's Toybox - World panel:
 * one button per choice, a text field with Send, a number field bound to a
 * live value, the Overview's checkbox and the pin button. On/off actions and
 * actions without inputs have no control of their own on a card: the card is
 * it (`./toybox-action-card.tsx`). The form of an action with several inputs is
 * `./toybox-input-form.tsx`.
 */
import React from 'react';
import { Pin } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import {
	resolveToyboxRunLabel,
	type ToyboxAction,
	type ToyboxCommandAction,
	type ToyboxLiveState,
	type ToyboxNumberAction,
	type ToyboxRunContext,
	type ToyboxToggleAction,
} from '@/lib/toybox/actions';
import { parseToyboxNumber } from '@/lib/toybox/commands';
import { cn } from '@/lib/utils';

export type ToyboxRun = (action: ToyboxAction, context: ToyboxRunContext) => Promise<boolean>;
export type ToyboxSetToggle = (action: ToyboxToggleAction, value: boolean, live: ToyboxLiveState) => Promise<boolean>;
export type ToyboxSetNumber = (action: ToyboxNumberAction, value: number, live: ToyboxLiveState) => Promise<boolean>;

/** The only input of an action, when it has exactly one. */
const getOnlyInput = (action: ToyboxAction) =>
	action.kind === 'command' && action.inputs.length === 1 ? action.inputs[0] : undefined;

/** The text input of an action that is a single text field (Broadcast). */
export const getTextInput = (action: ToyboxAction) => {
	const input = getOnlyInput(action);
	return input?.kind === 'text' ? input : undefined;
};

/** The choice input of an action that is a single choice (game mode). */
export const getChoiceInput = (action: ToyboxAction) => {
	const input = getOnlyInput(action);
	return input?.kind === 'choice' ? input : undefined;
};

/**
 * A live on/off value as a switch shows it. A flip shows at once; the next
 * answer from the server (a new `source` object, even with the same value)
 * replaces it, and a failed send puts the old value back.
 */
export const useOptimisticToggle = (value: boolean | null, source: unknown) => {
	const [optimistic, setOptimistic] = React.useState<boolean | null>(null);
	React.useEffect(() => setOptimistic(null), [source]);
	const shown = optimistic ?? value;
	const flip = async (send: (next: boolean, current: boolean) => Promise<boolean>) => {
		if (shown === null) return;
		setOptimistic(!shown);
		if (!(await send(!shown, shown))) setOptimistic(null);
	};
	return { shown, flip };
};

type ToggleProps = {
	action: ToyboxToggleAction;
	live: ToyboxLiveState;
	disabled: boolean;
	onSet: ToyboxSetToggle;
	idPrefix: string;
};

/**
 * A labelled checkbox for a live on/off value, where there is no card to be
 * the switch (the Overview's Toybox - World panel).
 */
export const ToyboxToggle: React.FC<ToggleProps> = ({ action, live, disabled, onSet, idPrefix }) => {
	const { shown, flip } = useOptimisticToggle(action.read(live), live);
	const id = `${idPrefix}-${action.id}`;

	return (
		<Label htmlFor={id} className='font-normal'>
			<Checkbox
				id={id}
				checked={shown === true}
				disabled={disabled || shown === null}
				onCheckedChange={() => void flip((next) => onSet(action, next, live))}
			/>
			{action.label}
		</Label>
	);
};

type TextFormProps = {
	action: ToyboxCommandAction;
	context: Omit<ToyboxRunContext, 'values'>;
	disabled: boolean;
	onRun: ToyboxRun;
	/** The action's icon on the button, where no card header shows it. */
	showIcon?: boolean;
};

/** A text field with a Send button; the text clears once it went out. */
export const ToyboxTextForm: React.FC<TextFormProps> = ({ action, context, disabled, onRun, showIcon }) => {
	const input = getTextInput(action);
	const [text, setText] = React.useState('');
	if (!input) return null;
	const runContext: ToyboxRunContext = { ...context, values: { [input.id]: text } };
	const canSend = action.build(runContext) !== null;
	const Icon = action.icon;

	const handleSubmit = async (event: React.FormEvent) => {
		event.preventDefault();
		if (!canSend) return;
		if (await onRun(action, runContext)) setText('');
	};

	return (
		<form className='flex gap-2' onSubmit={(event) => void handleSubmit(event)}>
			<Input
				value={text}
				onChange={(event) => setText(event.target.value)}
				maxLength={input.maxLength}
				placeholder={input.placeholder}
				aria-label={input.label}
				disabled={disabled}
			/>
			<Button type='submit' variant='secondary' disabled={disabled || !canSend} aria-label={action.label}>
				{showIcon && <Icon />}
				{resolveToyboxRunLabel(action, runContext)}
			</Button>
		</form>
	);
};

type ChoiceProps = {
	action: ToyboxCommandAction;
	context: Omit<ToyboxRunContext, 'values'>;
	disabled: boolean;
	onRun: ToyboxRun;
};

/** One button per option of the action's choice input; a click runs it. */
export const ToyboxChoiceButtons: React.FC<ChoiceProps> = ({ action, context, disabled, onRun }) => {
	const input = getChoiceInput(action);
	if (!input) return null;
	return (
		<div role='group' aria-label={input.label} className='flex flex-wrap gap-2'>
			{input.options.map((option) => (
				<Button
					key={option.value}
					variant='secondary'
					size='sm'
					disabled={disabled}
					onClick={() => void onRun(action, { ...context, values: { [input.id]: option.value } })}>
					{option.label}
				</Button>
			))}
		</div>
	);
};

type NumberRuleProps = {
	action: ToyboxNumberAction;
	live: ToyboxLiveState;
	disabled: boolean;
	onSet: ToyboxSetNumber;
	idPrefix: string;
};

/**
 * A field for a live whole number with Set. What you type stays until you
 * send it (a fresh reading from the server never overwrites it); a sent value
 * shows until the server's next answer replaces it.
 */
export const ToyboxNumberRule: React.FC<NumberRuleProps> = ({ action, live, disabled, onSet, idPrefix }) => {
	const value = action.read(live);
	const [draft, setDraft] = React.useState<string | null>(null);
	const [sent, setSent] = React.useState<number | null>(null);
	React.useEffect(() => setSent(null), [live]);
	const shown = draft ?? String(sent ?? value ?? '');
	const parsed = draft === null ? null : parseToyboxNumber(draft, action.rule);
	const canSet = parsed !== null && parsed !== (sent ?? value);
	const id = `${idPrefix}-${action.id}`;

	const handleSubmit = async (event: React.FormEvent) => {
		event.preventDefault();
		if (!canSet || parsed === null) return;
		if (await onSet(action, parsed, live)) {
			setSent(parsed);
			setDraft(null);
		}
	};

	return (
		<form className='flex items-center gap-2' onSubmit={(event) => void handleSubmit(event)}>
			<Input
				id={id}
				type='number'
				inputMode='numeric'
				min={action.rule.min}
				max={action.rule.max}
				value={shown}
				placeholder={value === null ? '–' : undefined}
				onChange={(event) => setDraft(event.target.value)}
				aria-label={action.label}
				disabled={disabled || value === null}
				className='w-28'
			/>
			{action.unit && <span className='text-xs text-muted-foreground'>{action.unit}</span>}
			<Button type='submit' variant='secondary' size='sm' disabled={disabled || !canSet}>
				Set
			</Button>
		</form>
	);
};

type PinProps = {
	label: string;
	pinned: boolean;
	/** The pins are still loading. */
	disabled: boolean;
	onPinnedChange: (pinned: boolean) => void;
	className?: string;
};

/** Pins an action to the Overview, or takes it off. Works while the server is offline. */
export const ToyboxPinButton: React.FC<PinProps> = ({ label, pinned, disabled, onPinnedChange, className }) => {
	const text = pinned ? `Unpin ${label} from the Overview` : `Pin ${label} to the Overview`;
	return (
		<Tooltip>
			<TooltipTrigger asChild>
				<Button
					variant='ghost'
					size='icon-sm'
					aria-pressed={pinned}
					aria-label={text}
					disabled={disabled}
					onClick={() => onPinnedChange(!pinned)}
					className={cn(pinned ? 'text-foreground' : 'text-muted-foreground', className)}>
					<Pin className={cn(pinned && 'fill-current')} />
				</Button>
			</TooltipTrigger>
			<TooltipContent>{pinned ? 'Pinned to the Overview' : 'Pin to the Overview'}</TooltipContent>
		</Tooltip>
	);
};
