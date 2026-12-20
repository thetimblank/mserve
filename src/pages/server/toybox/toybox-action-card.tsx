import React from 'react';
import { Button } from '@/components/ui/button';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	isToyboxFormAction,
	resolveToyboxRunLabel,
	type ToyboxAction,
	type ToyboxRunContext,
} from '@/lib/toybox/actions';
import { cn } from '@/lib/utils';
import {
	ToyboxChoiceButtons,
	ToyboxNumberRule,
	ToyboxPinButton,
	ToyboxTextForm,
	ToyboxToggle,
	getChoiceInput,
	getTextInput,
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
	/** The server can't take commands now (offline, busy, sending). */
	disabled: boolean;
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

/** One action in the Toybox tab: what it does, its control, and its pin. */
export const ToyboxActionCard: React.FC<Props> = ({
	action,
	context,
	players,
	disabled,
	unavailableReason,
	pinned,
	pinsLoading,
	onPinnedChange,
	onRun,
	onSetToggle,
	onSetNumber,
}) => {
	const Icon = action.icon;
	const controlDisabled = disabled || unavailableReason !== null;

	const control = (() => {
		if (action.kind === 'toggle') {
			return (
				<ToyboxToggle
					action={action}
					live={context.live}
					disabled={controlDisabled}
					onSet={onSetToggle}
					idPrefix='toybox'
				/>
			);
		}
		if (action.kind === 'number') {
			return (
				<ToyboxNumberRule
					action={action}
					live={context.live}
					disabled={controlDisabled}
					onSet={onSetNumber}
					idPrefix='toybox'
				/>
			);
		}
		if (action.kind === 'command' && isToyboxFormAction(action)) {
			return (
				<ToyboxInputForm
					action={action}
					context={context}
					players={players}
					disabled={controlDisabled}
					onRun={onRun}
				/>
			);
		}
		if (action.kind === 'command' && getTextInput(action)) {
			return <ToyboxTextForm action={action} context={context} disabled={controlDisabled} onRun={onRun} />;
		}
		if (action.kind === 'command' && getChoiceInput(action)) {
			return <ToyboxChoiceButtons action={action} context={context} disabled={controlDisabled} onRun={onRun} />;
		}
		const runContext: ToyboxRunContext = { ...context, values: {} };
		return (
			<Button
				variant={action.destructive ? 'destructive-secondary' : 'secondary'}
				size='sm'
				className='w-fit'
				disabled={controlDisabled}
				onClick={() => void onRun(action, runContext)}>
				<Icon />
				{resolveToyboxRunLabel(action, runContext)}
			</Button>
		);
	})();

	return (
		<article
			aria-label={action.label}
			className='flex flex-col gap-3 rounded-xl border-2 bg-card p-4 dark:border-none dark:bg-secondary/40'>
			<div className='flex items-start gap-3'>
				<span
					className={cn(
						'flex size-8 shrink-0 items-center justify-center rounded-lg bg-secondary text-muted-foreground [&_svg]:size-4',
						action.destructive && 'text-destructive',
					)}>
					<Icon />
				</span>
				<div className='min-w-0 flex-1'>
					<h3 className='text-sm font-semibold'>{action.label}</h3>
					<p className='text-xs text-muted-foreground'>{action.description}</p>
				</div>
				{action.pinnable && (
					<ToyboxPinButton
						label={action.label}
						pinned={pinned}
						disabled={pinsLoading}
						onPinnedChange={onPinnedChange}
						className='-mt-1 -mr-1'
					/>
				)}
			</div>
			{control}
			{unavailableReason && <p className='text-xs text-muted-foreground'>{unavailableReason}</p>}
		</article>
	);
};
