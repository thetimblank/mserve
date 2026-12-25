import React from 'react';
import type { OnlinePlayer } from '@/lib/player-actions';
import { TOGGLE_OFF_SURFACE, TOGGLE_ON_SURFACE } from '@/lib/toggle-surface';
import {
	isToyboxFormAction,
	type ToyboxAction,
	type ToyboxBanIpAction,
	type ToyboxCommandAction,
	type ToyboxRunContext,
	type ToyboxToggleAction,
} from '@/lib/toybox/actions';
import { cn } from '@/lib/utils';
import {
	ToyboxChoiceButtons,
	ToyboxNumberRule,
	ToyboxPinButton,
	ToyboxTextForm,
	getChoiceInput,
	getTextInput,
	useOptimisticToggle,
	type ToyboxRun,
	type ToyboxSetNumber,
	type ToyboxSetToggle,
} from './toybox-controls';
import { ToyboxInputForm } from './toybox-input-form';

type Props = {
	action: ToyboxAction;
	context: Omit<ToyboxRunContext, 'values'>;
	/** The players online now, for actions that pick a second player. */
	players: readonly OnlinePlayer[];
	/** The server can't take this action now (offline, busy, no one to act on). */
	disabled: boolean;
	/** An action is being sent: clicks are ignored until it went out. */
	sending: boolean;
	/** The server answered for its game rules, so a missing one is unreadable. */
	rulesRead: boolean;
	/** Why this action can't run here (old version, the picked player), shown on the card. */
	unavailableReason: string | null;
	pinned: boolean;
	/** The pins are still loading. */
	pinsLoading: boolean;
	onPinnedChange: (pinned: boolean) => void;
	onRun: ToyboxRun;
	onSetToggle: ToyboxSetToggle;
	onSetNumber: ToyboxSetNumber;
};

const UNREAD_RULE_REASON = "The server didn't report this rule.";

type PinState = Pick<Props, 'pinned' | 'pinsLoading' | 'onPinnedChange'>;

type CardControl = {
	/** `switch` for on/off; a plain button runs the action (or can't say on or off yet). */
	role?: 'switch';
	checked?: boolean;
	disabled: boolean;
	sending: boolean;
	onClick: () => void;
};

type FrameProps = PinState & {
	action: ToyboxAction;
	/** Makes the whole card this control. Without it the card holds its own controls. */
	control?: CardControl;
	/** What the card can do is not available: its icon and texts dim, the pin doesn't. */
	dimmed: boolean;
	reason: string | null;
	children?: React.ReactNode;
};

/** A card's icon, title, description and pin, and the control when the card is one. */
const CardFrame: React.FC<FrameProps> = ({
	action,
	control,
	dimmed,
	reason,
	pinned,
	pinsLoading,
	onPinnedChange,
	children,
}) => {
	const id = React.useId();
	const titleId = `${id}-title`;
	const descriptionId = `${id}-description`;
	const reasonId = `${id}-reason`;
	const Icon = action.icon;
	const isSwitch = control?.role === 'switch';
	const isOn = isSwitch && control.checked === true;
	const clickable = control !== undefined && !control.disabled;
	const describedBy = [action.description && descriptionId, reason && reasonId].filter(Boolean).join(' ');

	return (
		<article
			aria-label={action.label}
			className={cn(
				'relative flex flex-col gap-3 rounded-xl border-2 p-4 transition-colors',
				isOn ? TOGGLE_ON_SURFACE : TOGGLE_OFF_SURFACE,
				action.destructive && 'border-destructive/40 dark:border-destructive/70',
				clickable &&
					(isOn
						? 'hover:bg-accent/25 dark:hover:bg-accent/35'
						: action.destructive
							? 'hover:bg-destructive/10 dark:hover:bg-destructive/20'
							: 'hover:bg-secondary dark:hover:bg-secondary/80'),
				control?.disabled && 'cursor-not-allowed',
			)}>
			{/* Laid over the card, so the card stays one click target and the pin stays a separate button. */}
			{control && (
				<button
					type='button'
					role={control.role}
					aria-checked={isSwitch ? control.checked : undefined}
					aria-labelledby={titleId}
					aria-describedby={describedBy || undefined}
					aria-disabled={control.sending || undefined}
					disabled={control.disabled}
					onClick={control.onClick}
					// A held Enter would run the action over and over.
					onKeyDown={(event) => {
						if (event.repeat) event.preventDefault();
					}}
					className='absolute -inset-0.5 cursor-pointer rounded-xl outline-none focus-visible:ring-[3px] focus-visible:ring-ring/60 disabled:cursor-not-allowed'
				/>
			)}
			{/* The title, On/Off and the pin share a first line as tall as the icon, so they always line up. */}
			<div className='flex items-start gap-3'>
				<span
					className={cn(
						'flex size-8 shrink-0 items-center justify-center rounded-lg bg-secondary text-muted-foreground [&_svg]:size-4',
						isOn && 'bg-accent text-accent-foreground',
						action.destructive && 'text-destructive dark:text-red-400',
						dimmed && 'opacity-50',
					)}>
					<Icon />
				</span>
				<div className={cn('min-w-0 flex-1', dimmed && 'opacity-50')}>
					<h3
						id={titleId}
						className={cn(
							'py-1.5 text-sm leading-5 font-semibold',
							action.destructive && 'text-destructive dark:text-red-400',
						)}>
						{action.label}
					</h3>
					{action.description && (
						<p id={descriptionId} className='-mt-1 text-xs text-muted-foreground'>
							{action.description}
						</p>
					)}
				</div>
				{isSwitch && (
					// The switch says this to a screen reader itself.
					<span
						aria-hidden
						className={cn(
							'flex h-8 w-6 shrink-0 items-center justify-end text-xs font-semibold',
							!isOn && 'text-muted-foreground',
							dimmed && 'opacity-50',
						)}>
						{isOn ? 'On' : 'Off'}
					</span>
				)}
				{action.pinnable ? (
					<ToyboxPinButton
						label={action.label}
						pinned={pinned}
						disabled={pinsLoading}
						onPinnedChange={onPinnedChange}
						className='relative z-10 -mr-1'
					/>
				) : (
					// Keeps On/Off where it is on the cards that have a pin.
					isSwitch && <span className='-mr-1 size-8 shrink-0' />
				)}
			</div>
			{children}
			{reason && (
				<p id={reasonId} className='text-xs text-muted-foreground'>
					{reason}
				</p>
			)}
		</article>
	);
};

/** One run at a time from a card: clicks while one is going out do nothing. */
const useOneAtATime = (sending: boolean) => {
	const running = React.useRef(false);
	return async (work: () => Promise<unknown>) => {
		if (sending || running.current) return;
		running.current = true;
		try {
			await work();
		} finally {
			running.current = false;
		}
	};
};

/** A game rule that is on or off: the card is the switch. */
const RuleSwitchCard: React.FC<Props & { action: ToyboxToggleAction }> = (props) => {
	const { action, context, disabled, sending, rulesRead, unavailableReason, onSetToggle } = props;
	const { shown, flip } = useOptimisticToggle(action.read(context.live), context.live);
	const oneAtATime = useOneAtATime(sending);
	const controlDisabled = disabled || unavailableReason !== null || shown === null;

	return (
		<CardFrame
			{...props}
			dimmed={controlDisabled}
			reason={unavailableReason ?? (rulesRead && shown === null ? UNREAD_RULE_REASON : null)}
			control={{
				// Neither on nor off is known: a switch would have to claim one.
				role: shown === null ? undefined : 'switch',
				checked: shown ?? undefined,
				disabled: controlDisabled,
				sending,
				onClick: () => void oneAtATime(() => flip((next) => onSetToggle(action, next, context.live))),
			}}
		/>
	);
};

/** A command that turns something about the picked player on and off (Operator). */
const PlayerSwitchCard: React.FC<Props & { action: ToyboxCommandAction; flag: 'isOp' }> = (props) => {
	const { action, flag, context, disabled, sending, unavailableReason, onRun } = props;
	const { player } = context;
	const { shown, flip } = useOptimisticToggle(player ? player[flag] : null, player);
	const oneAtATime = useOneAtATime(sending);
	const controlDisabled = disabled || unavailableReason !== null || shown === null;

	return (
		<CardFrame
			{...props}
			dimmed={controlDisabled}
			reason={unavailableReason}
			control={{
				role: shown === null ? undefined : 'switch',
				checked: shown ?? undefined,
				disabled: controlDisabled,
				sending,
				// The command is built from the state the card shows, which can be ahead of the player list.
				onClick: () =>
					void oneAtATime(() =>
						flip(async (_next, current) =>
							player ? onRun(action, { ...context, player: { ...player, [flag]: current }, values: {} }) : false,
						),
					),
			}}
		/>
	);
};

/** An action that needs no input: a click anywhere on the card runs it. */
const RunCard: React.FC<Props & { action: ToyboxCommandAction | ToyboxBanIpAction }> = (props) => {
	const { action, context, disabled, sending, unavailableReason, onRun } = props;
	const oneAtATime = useOneAtATime(sending);
	const controlDisabled = disabled || unavailableReason !== null;

	return (
		<CardFrame
			{...props}
			dimmed={controlDisabled}
			reason={unavailableReason}
			control={{
				disabled: controlDisabled,
				sending,
				onClick: () => void oneAtATime(() => onRun(action, { ...context, values: {} })),
			}}
		/>
	);
};

/** An action with something to fill in or choose: the controls sit in the card. */
const ControlsCard: React.FC<Props> = (props) => {
	const { action, context, players, sending, rulesRead, unavailableReason, onRun, onSetNumber } = props;
	const controlDisabled = props.disabled || unavailableReason !== null;
	const disabled = controlDisabled || sending;
	const value = action.kind === 'number' ? action.read(context.live) : undefined;

	const control = (() => {
		if (action.kind === 'number') {
			return (
				<ToyboxNumberRule
					action={action}
					live={context.live}
					disabled={disabled}
					onSet={onSetNumber}
					idPrefix='toybox'
				/>
			);
		}
		if (action.kind !== 'command') return null;
		if (isToyboxFormAction(action)) {
			return (
				<ToyboxInputForm
					action={action}
					context={context}
					players={players}
					disabled={disabled}
					onRun={onRun}
				/>
			);
		}
		if (getTextInput(action)) {
			return <ToyboxTextForm action={action} context={context} disabled={disabled} onRun={onRun} />;
		}
		if (getChoiceInput(action)) {
			return <ToyboxChoiceButtons action={action} context={context} disabled={disabled} onRun={onRun} />;
		}
		return null;
	})();

	return (
		<CardFrame
			{...props}
			dimmed={controlDisabled || value === null}
			reason={unavailableReason ?? (rulesRead && value === null ? UNREAD_RULE_REASON : null)}>
			{control}
		</CardFrame>
	);
};

/** One action in the Toybox tab: what it does, its control, and its pin. */
export const ToyboxActionCard: React.FC<Props> = (props) => {
	const { action, context } = props;
	if (action.kind === 'toggle') return <RuleSwitchCard {...props} action={action} />;
	if (action.kind === 'ban-ip') return <RunCard {...props} action={action} />;
	if (action.kind === 'command' && action.inputs.length === 0) {
		return action.switchFlag ? (
			<PlayerSwitchCard key={context.player?.name} {...props} action={action} flag={action.switchFlag} />
		) : (
			<RunCard {...props} action={action} />
		);
	}
	return <ControlsCard {...props} />;
};
