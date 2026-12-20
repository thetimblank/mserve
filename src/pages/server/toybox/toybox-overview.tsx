/**
 * The Toybox's parts on the Overview: the "Open Toybox" header link, the
 * Toybox - World panel (pinned actions without a player) and the pinned
 * actions in each player's menu.
 */
import React from 'react';
import { ArrowUpRight, ToyBrick } from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '@/components/ui/button';
import {
	DropdownMenu,
	DropdownMenuContent,
	DropdownMenuItem,
	DropdownMenuSeparator,
	DropdownMenuSub,
	DropdownMenuSubContent,
	DropdownMenuSubTrigger,
	DropdownMenuTrigger,
} from '@/components/ui/dropdown-menu';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	getToyboxSectionUrl,
	isToyboxFormAction,
	resolveToyboxRunLabel,
	type ToyboxAction,
	type ToyboxLiveState,
	type ToyboxRunContext,
	type ToyboxSectionId,
} from '@/lib/toybox/actions';
import {
	ToyboxTextForm,
	ToyboxToggle,
	getChoiceInput,
	getTextInput,
	type ToyboxRun,
	type ToyboxSetToggle,
} from './toybox-controls';

/** The small header link to a Toybox section. */
export const OpenToyboxLink: React.FC<{ serverId: string; section: ToyboxSectionId }> = ({ serverId, section }) => (
	<Link
		to={getToyboxSectionUrl(serverId, section)}
		className='inline-flex items-center gap-0.5 rounded-sm text-xs text-muted-foreground hover:text-foreground'>
		Open Toybox
		<ArrowUpRight className='size-3.5' />
	</Link>
);

type WorldPanelProps = {
	serverId: string;
	/** The pinned actions without a player, already filtered by the server's version. */
	actions: readonly ToyboxAction[];
	live: ToyboxLiveState;
	disabled: boolean;
	/** No one is online: the actions for everyone (`needsPlayersOnline`) are disabled. */
	nobodyOnline: boolean;
	onRun: ToyboxRun;
	onSetToggle: ToyboxSetToggle;
};

/**
 * The Toybox - World panel: the pinned actions that need no player. Buttons
 * first, then on/off rules, then the ones that take text (Broadcast).
 */
export const ToyboxWorldPanel: React.FC<WorldPanelProps> = ({
	serverId,
	actions,
	live,
	disabled,
	nobodyOnline,
	onRun,
	onSetToggle,
}) => {
	const context: Omit<ToyboxRunContext, 'values'> = { player: null, live };
	const buttons = actions.filter(
		(action) => action.kind !== 'toggle' && !getTextInput(action) && !isToyboxFormAction(action),
	);
	const toggles = actions.filter((action) => action.kind === 'toggle');
	const forms = actions.filter((action) => getTextInput(action));
	const waitsForPlayers = nobodyOnline && buttons.some((action) => action.needsPlayersOnline);

	return (
		<div className='mt-auto flex flex-col gap-3 border-t-2 px-6 py-4 dark:border-background/60'>
			<div className='flex items-center justify-between gap-4'>
				<h3 className='text-xs font-semibold uppercase tracking-wide text-muted-foreground'>Toybox - World</h3>
				<OpenToyboxLink serverId={serverId} section='world' />
			</div>
			{actions.length === 0 && (
				<p className='text-sm text-muted-foreground'>Nothing pinned. Pin actions in the Toybox to see them here.</p>
			)}
			{buttons.length > 0 && (
				<div className='grid grid-cols-2 gap-2'>
					{buttons.map((action) => (
						<WorldButton
							key={action.id}
							action={action}
							context={context}
							disabled={disabled || (nobodyOnline && action.needsPlayersOnline === true)}
							onRun={onRun}
						/>
					))}
				</div>
			)}
			{waitsForPlayers && (
				<p className='text-xs text-muted-foreground'>Actions for everyone work once someone is online.</p>
			)}
			{toggles.map(
				(action) =>
					action.kind === 'toggle' && (
						<ToyboxToggle
							key={action.id}
							action={action}
							live={live}
							disabled={disabled}
							onSet={onSetToggle}
							showLabel
							idPrefix='overview-toybox'
						/>
					),
			)}
			{forms.map(
				(action) =>
					action.kind === 'command' && (
						<ToyboxTextForm key={action.id} action={action} context={context} disabled={disabled} onRun={onRun} />
					),
			)}
		</div>
	);
};

type WorldButtonProps = {
	action: ToyboxAction;
	context: Omit<ToyboxRunContext, 'values'>;
	disabled: boolean;
	onRun: ToyboxRun;
};

/** A button that runs the action, or opens its choices. */
const WorldButton: React.FC<WorldButtonProps> = ({ action, context, disabled, onRun }) => {
	const Icon = action.icon;
	const choice = getChoiceInput(action);
	const runContext: ToyboxRunContext = { ...context, values: {} };
	const variant = action.destructive ? 'destructive-secondary' : 'secondary';
	if (!choice) {
		return (
			<Button variant={variant} size='sm' disabled={disabled} onClick={() => void onRun(action, runContext)}>
				<Icon />
				{resolveToyboxRunLabel(action, runContext)}
			</Button>
		);
	}
	return (
		<DropdownMenu>
			<DropdownMenuTrigger asChild>
				<Button variant={variant} size='sm' disabled={disabled}>
					<Icon />
					{action.label}
				</Button>
			</DropdownMenuTrigger>
			<DropdownMenuContent align='start'>
				{choice.options.map((option) => (
					<DropdownMenuItem
						key={option.value}
						onSelect={() => void onRun(action, { ...context, values: { [choice.id]: option.value } })}>
						{option.label}
					</DropdownMenuItem>
				))}
			</DropdownMenuContent>
		</DropdownMenu>
	);
};

type PlayerMenuProps = {
	serverId: string;
	player: OnlinePlayer;
	/** The pinned player actions, already filtered by the server's version. */
	actions: readonly ToyboxAction[];
	live: ToyboxLiveState;
	onRun: ToyboxRun;
};

/**
 * A player's pinned actions, as menu items. Actions that don't apply to this
 * player (already whitelisted) are left out, and actions that take text or
 * several values are only in the Toybox. Destructive ones come after a separator.
 */
export const ToyboxPlayerMenuItems: React.FC<PlayerMenuProps> = ({ serverId, player, actions, live, onRun }) => {
	const context: ToyboxRunContext = { player, values: {}, live };
	const shown = actions.filter(
		(action) => !getTextInput(action) && !isToyboxFormAction(action) && !action.unavailableFor?.(player),
	);
	const firstDestructive = shown.findIndex((action) => action.destructive);

	return (
		<>
			{shown.map((action, index) => {
				const Icon = action.icon;
				const choice = getChoiceInput(action);
				const separator = index > 0 && index === firstDestructive && <DropdownMenuSeparator />;
				if (choice) {
					return (
						<React.Fragment key={action.id}>
							{separator}
							<DropdownMenuSub>
								<DropdownMenuSubTrigger>
									<Icon /> {action.label}
								</DropdownMenuSubTrigger>
								<DropdownMenuSubContent>
									{choice.options.map((option) => (
										<DropdownMenuItem
											key={option.value}
											onSelect={() => void onRun(action, { ...context, values: { [choice.id]: option.value } })}>
											{option.label}
										</DropdownMenuItem>
									))}
								</DropdownMenuSubContent>
							</DropdownMenuSub>
						</React.Fragment>
					);
				}
				return (
					<React.Fragment key={action.id}>
						{separator}
						<DropdownMenuItem
							variant={action.destructive ? 'destructive' : 'default'}
							onSelect={() => void onRun(action, context)}>
							<Icon /> {resolveToyboxRunLabel(action, context)}
						</DropdownMenuItem>
					</React.Fragment>
				);
			})}
			{shown.length > 0 && <DropdownMenuSeparator />}
			<DropdownMenuItem asChild>
				<Link to={getToyboxSectionUrl(serverId, 'players')}>
					<ToyBrick /> More in the Toybox
				</Link>
			</DropdownMenuItem>
		</>
	);
};
