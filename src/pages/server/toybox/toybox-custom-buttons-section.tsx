/**
 * The Custom buttons section: the user's own buttons (name, color, commands
 * run in order, a target, an optional confirm), saved as they change
 * (auto-save) in `.mserve-toybox.json`, also while the server is offline.
 * Each one runs here, pins to the Overview (`custom:<id>`) and can be run by
 * a schedule. Running goes through the Toybox runner, like any action.
 */
import React from 'react';
import { Plus, X } from 'lucide-react';
import { AutoSaveIndicator } from '@/components/auto-save/auto-save-indicator';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import type { OnlinePlayer } from '@/lib/player-actions';
import type { ToyboxLiveState } from '@/lib/toybox/actions';
import {
	PLAYER_PLACEHOLDER,
	buildCustomButtonAction,
	getCustomButtonPinId,
	resolveCustomButtonLabel,
	resolveCustomButtonNote,
	resolveCustomButtonProblem,
	resolveCustomButtonSetupProblem,
} from '@/lib/toybox/custom-buttons';
import {
	BUTTON_TARGET_OPTIONS,
	MAX_BUTTON_COMMANDS,
	MAX_BUTTON_NAME_LENGTH,
	MAX_CUSTOM_COMMAND_LENGTH,
	MAX_TOYBOX_ENTRIES,
	newToyboxCustomButton,
	type ServerToyboxSchedulesPatch,
	type ToyboxButtonTarget,
	type ToyboxCustomButton,
} from '@/lib/toybox/schedules';
import { TOYBOX_CARD_CLASS } from './toybox-announcements-editor';
import { ToyboxPinButton, type ToyboxRun } from './toybox-controls';
import { ToyboxPlayerPicker, useDefaultPickedPlayer } from './toybox-player-picker';
import { ToyboxColorSelect, ToyboxField } from './toybox-schedule-fields';
import { useToyboxDraft } from './use-toybox-draft';

type Props = {
	buttons: readonly ToyboxCustomButton[];
	save: (patch: ServerToyboxSchedulesPatch) => Promise<void>;
	/** The online players, `null` while the list is unknown (RCON off, still loading). */
	players: readonly OnlinePlayer[] | null;
	live: ToyboxLiveState;
	/** Buttons can run (online, not busy, not sending). */
	canRun: boolean;
	onRun: ToyboxRun;
	pins: ReadonlySet<string>;
	pinsLoading: boolean;
	onPinnedChange: (id: string, pinned: boolean) => void;
};

const commandPlaceholder = (target: ToyboxButtonTarget) =>
	target === 'none' ? 'time set day' : `give ${PLAYER_PLACEHOLDER} diamond 1`;

export const ToyboxCustomButtonsSection: React.FC<Props> = ({
	buttons,
	save,
	players,
	live,
	canRun,
	onRun,
	pins,
	pinsLoading,
	onPinnedChange,
}) => {
	const { draft, setDraft, status, flush, retry } = useToyboxDraft<readonly ToyboxCustomButton[]>({
		initial: buttons,
		save: (next) => save({ customButtons: next }),
		what: 'the custom buttons',
	});
	const [pickedName, setPickedName] = React.useState<string | null>(null);
	const online = React.useMemo(() => players ?? [], [players]);
	useDefaultPickedPlayer(online, pickedName, setPickedName);
	const picked = online.find((entry) => entry.name === pickedName) ?? null;
	const names = React.useMemo(() => (players ? players.map((entry) => entry.name) : null), [players]);
	const needsPicker = draft.some((button) => button.target === 'player');

	const update = (id: string, change: Partial<ToyboxCustomButton>) =>
		setDraft((current) => current.map((button) => (button.id === id ? { ...button, ...change } : button)));
	const setCommand = (button: ToyboxCustomButton, index: number, value: string) =>
		update(button.id, { commands: button.commands.map((command, at) => (at === index ? value : command)) });

	return (
		<div className='flex flex-col gap-4' onBlur={flush}>
			<AutoSaveIndicator status={status} onRetry={() => void retry()} />
			<div className='flex flex-wrap items-end justify-between gap-3'>
				<p className='max-w-prose text-sm text-muted-foreground'>
					Each button sends its commands to the server console in order. With a player target,{' '}
					<code className='font-mono'>{PLAYER_PLACEHOLDER}</code> becomes the player's name. Pin a button to show it
					on the Overview, or run it from a schedule.
				</p>
				<Button
					variant='secondary'
					size='sm'
					disabled={draft.length >= MAX_TOYBOX_ENTRIES}
					onClick={() => setDraft((current) => [...current, newToyboxCustomButton()])}>
					<Plus />
					Add button
				</Button>
			</div>
			{needsPicker && canRun && players && players.length > 0 && (
				<ToyboxField label='Player for buttons that pick one' htmlFor='toybox-custom-player' className='max-w-xs'>
					<ToyboxPlayerPicker
						id='toybox-custom-player'
						players={online}
						value={pickedName}
						onChange={setPickedName}
						label='Player for buttons that pick one'
					/>
				</ToyboxField>
			)}
			{draft.length === 0 && <p className='text-sm text-muted-foreground'>No custom buttons yet.</p>}
			{draft.map((button) => {
				const prefix = `toybox-button-${button.id}`;
				const label = resolveCustomButtonLabel(button);
				const action = buildCustomButtonAction(button);
				const pinId = getCustomButtonPinId(button);
				const problem = resolveCustomButtonProblem(button, { player: picked?.name ?? null, players: names });
				// How it is set up matters offline too; who it runs for only while it can run.
				const shownProblem = canRun ? problem : resolveCustomButtonSetupProblem(button);
				const note = resolveCustomButtonNote(button);
				return (
					<article key={button.id} aria-label={`Button ${label}`} className={TOYBOX_CARD_CLASS}>
						<div className='flex flex-wrap items-start gap-3'>
							<ToyboxField label='Name' htmlFor={`${prefix}-name`} className='min-w-40 flex-[2]'>
								<Input
									id={`${prefix}-name`}
									value={button.name}
									maxLength={MAX_BUTTON_NAME_LENGTH}
									placeholder='My button'
									onChange={(event) => update(button.id, { name: event.target.value })}
								/>
							</ToyboxField>
							<ToyboxField label='Color' htmlFor={`${prefix}-color`} className='min-w-32 flex-1'>
								<ToyboxColorSelect
									id={`${prefix}-color`}
									label={`${label} color`}
									value={button.color}
									onChange={(color) => update(button.id, { color })}
								/>
							</ToyboxField>
							<ToyboxField label='Runs for' htmlFor={`${prefix}-target`} className='min-w-40 flex-1'>
								<Select
									value={button.target}
									onValueChange={(target) => update(button.id, { target: target as ToyboxButtonTarget })}>
									<SelectTrigger id={`${prefix}-target`} aria-label={`${label} runs for`} className='w-full'>
										<SelectValue />
									</SelectTrigger>
									<SelectContent>
										{BUTTON_TARGET_OPTIONS.map((option) => (
											<SelectItem key={option.value} value={option.value}>
												{option.label}
											</SelectItem>
										))}
									</SelectContent>
								</Select>
							</ToyboxField>
						</div>
						<fieldset className='flex flex-col gap-2'>
							<legend className='mb-1.5 text-xs text-muted-foreground'>Commands, run in order</legend>
							{button.commands.map((command, index) => (
								<div key={index} className='flex items-center gap-2'>
									<Input
										value={command}
										maxLength={MAX_CUSTOM_COMMAND_LENGTH}
										placeholder={commandPlaceholder(button.target)}
										aria-label={`${label} command ${index + 1}`}
										autoComplete='off'
										spellCheck={false}
										className='font-mono'
										onChange={(event) => setCommand(button, index, event.target.value)}
									/>
									{button.commands.length > 1 && (
										<Button
											variant='ghost'
											size='icon-sm'
											aria-label={`Remove ${label} command ${index + 1}`}
											onClick={() =>
												update(button.id, { commands: button.commands.filter((_, at) => at !== index) })
											}>
											<X />
										</Button>
									)}
								</div>
							))}
							<Button
								variant='ghost'
								size='sm'
								className='w-fit'
								disabled={button.commands.length >= MAX_BUTTON_COMMANDS}
								onClick={() => update(button.id, { commands: [...button.commands, ''] })}>
								Add command
							</Button>
						</fieldset>
						<div className='flex flex-wrap items-center gap-2'>
							<Label htmlFor={`${prefix}-confirm`} className='mr-2 font-normal'>
								<Checkbox
									id={`${prefix}-confirm`}
									checked={button.confirm}
									onCheckedChange={(checked) => update(button.id, { confirm: checked === true })}
								/>
								Ask before running
							</Label>
							<Button
								variant='secondary'
								size='sm'
								disabled={!canRun || problem !== null}
								aria-label={button.target === 'player' && picked ? undefined : `Run ${label}`}
								onClick={() =>
									void onRun(action, { player: picked, values: {}, live, players: names })
								}>
								{button.target === 'player' && picked ? `Run for ${picked.name}` : 'Run'}
							</Button>
							<ToyboxPinButton
								label={label}
								pinned={pins.has(pinId)}
								disabled={pinsLoading}
								onPinnedChange={(pinned) => onPinnedChange(pinId, pinned)}
							/>
							<Button
								variant='destructive-secondary'
								size='sm'
								className='ml-auto'
								aria-label={`Delete button ${label}`}
								onClick={() => {
									setDraft((current) => current.filter((other) => other.id !== button.id));
									onPinnedChange(pinId, false);
								}}>
								Delete
							</Button>
						</div>
						{shownProblem && <p className='text-xs text-muted-foreground'>{shownProblem}</p>}
					{!shownProblem && note && <p className='text-xs text-muted-foreground'>{note}</p>}
					</article>
				);
			})}
		</div>
	);
};
