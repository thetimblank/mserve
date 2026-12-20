/**
 * The form of an action with several inputs (teleport, give item, effects):
 * one field per input and a run button that stays disabled until the command
 * can be built from the values. Used on the Toybox cards only.
 */
import React from 'react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import type { OnlinePlayer } from '@/lib/player-actions';
import {
	resolveToyboxRunLabel,
	type ToyboxCommandAction,
	type ToyboxInput,
	type ToyboxRunContext,
} from '@/lib/toybox/actions';
import { meetsMinVersion, parseToyboxNumber } from '@/lib/toybox/commands';
import { ToyboxPlayerPicker, useDefaultPickedPlayer } from './toybox-player-picker';
import type { ToyboxRun } from './toybox-controls';

/** What each input starts with: a number's default, a choice's first option, else empty. */
const getInitialValues = (action: ToyboxCommandAction): Record<string, string> =>
	Object.fromEntries(
		action.inputs.map((input) => [
			input.id,
			input.kind === 'number' ? input.defaultValue : input.kind === 'choice' ? (input.options[0]?.value ?? '') : '',
		]),
	);

type PlayerFieldProps = {
	id: string;
	input: Extract<ToyboxInput, { kind: 'player' }>;
	players: readonly OnlinePlayer[];
	value: string;
	onChange: (value: string) => void;
	avoid: string | null;
	/** False while the action's own player isn't known yet, so the default can't be that player. */
	canDefault: boolean;
	disabled: boolean;
};

const PlayerField: React.FC<PlayerFieldProps> = ({
	id,
	input,
	players,
	value,
	onChange,
	avoid,
	canDefault,
	disabled,
}) => {
	useDefaultPickedPlayer(canDefault ? players : [], value || null, onChange, avoid);
	return (
		<ToyboxPlayerPicker
			players={players}
			id={id}
			value={value || null}
			onChange={onChange}
			label={input.label}
			avoid={avoid}
			disabled={disabled}
		/>
	);
};

type Props = {
	action: ToyboxCommandAction;
	context: Omit<ToyboxRunContext, 'values'>;
	/** The players online now, for player inputs. */
	players: readonly OnlinePlayer[];
	/** The server's Minecraft version, to offer only the suggestions that exist on it. */
	version: string | null;
	disabled: boolean;
	onRun: ToyboxRun;
};

export const ToyboxInputForm: React.FC<Props> = ({ action, context, players, version, disabled, onRun }) => {
	const formId = React.useId();
	const [values, setValues] = React.useState(() => getInitialValues(action));
	const runContext: ToyboxRunContext = { ...context, values };
	// A picked player who left stays picked, but nothing is sent to them.
	const pickedPlayerLeft = action.inputs.some(
		(input) => input.kind === 'player' && !players.some((entry) => entry.name === values[input.id]),
	);
	const canRun = !pickedPlayerLeft && action.build(runContext) !== null;
	const Icon = action.icon;
	const setValue = React.useCallback(
		(id: string, value: string) => setValues((current) => ({ ...current, [id]: value })),
		[],
	);

	const renderField = (input: ToyboxInput) => {
		const fieldId = `${formId}-${input.id}`;
		const value = values[input.id] ?? '';
		switch (input.kind) {
			case 'player':
				return (
					<PlayerField
						id={fieldId}
						input={input}
						players={players}
						value={value}
						onChange={(next) => setValue(input.id, next)}
						avoid={context.player?.name ?? null}
						canDefault={!action.needsPlayer || context.player !== null}
						disabled={disabled}
					/>
				);
			case 'choice':
				return (
					<Select value={value} onValueChange={(next) => setValue(input.id, next)} disabled={disabled}>
						<SelectTrigger id={fieldId} aria-label={input.label} className='w-full'>
							<SelectValue />
						</SelectTrigger>
						<SelectContent>
							{input.options.map((option) => (
								<SelectItem key={option.value} value={option.value}>
									{option.label}
								</SelectItem>
							))}
						</SelectContent>
					</Select>
				);
			case 'number':
				return (
					<Input
						id={fieldId}
						inputMode={input.rule.integer ? 'numeric' : 'decimal'}
						value={value}
						onChange={(event) => setValue(input.id, event.target.value)}
						aria-invalid={parseToyboxNumber(value, input.rule) === null}
						disabled={disabled}
					/>
				);
			case 'text': {
				const suggestions = (input.suggestions ?? []).filter((entry) => meetsMinVersion(version, entry.minVersion ?? '0'));
				return (
					<>
						<Input
							id={fieldId}
							value={value}
							onChange={(event) => setValue(input.id, event.target.value)}
							maxLength={input.maxLength}
							placeholder={input.placeholder}
							list={suggestions.length > 0 ? `${fieldId}-list` : undefined}
							autoComplete='off'
							spellCheck={false}
							disabled={disabled}
						/>
						{suggestions.length > 0 && (
							<datalist id={`${fieldId}-list`}>
								{suggestions.map((entry) => (
									<option key={entry.value} value={entry.value} />
								))}
							</datalist>
						)}
					</>
				);
			}
		}
	};

	const handleSubmit = (event: React.FormEvent) => {
		event.preventDefault();
		if (canRun && !disabled) void onRun(action, runContext);
	};

	return (
		<form className='flex flex-col gap-3' onSubmit={handleSubmit}>
			<div className='flex flex-wrap gap-3'>
				{action.inputs.map((input) => (
					<div key={input.id} className='flex min-w-24 flex-1 flex-col gap-1.5'>
						<Label htmlFor={`${formId}-${input.id}`} className='text-xs font-normal text-muted-foreground'>
							{input.label}
						</Label>
						{renderField(input)}
						{input.kind === 'number' && parseToyboxNumber(values[input.id], input.rule) === null && (
							<p className='text-xs text-muted-foreground'>
								{input.rule.integer ? 'A whole number' : 'A number'} from {input.rule.min} to {input.rule.max}.
							</p>
						)}
					</div>
				))}
			</div>
			<Button
				type='submit'
				variant={action.destructive ? 'destructive-secondary' : 'secondary'}
				size='sm'
				className='w-fit'
				disabled={disabled || !canRun}>
				<Icon />
				{resolveToyboxRunLabel(action, runContext)}
			</Button>
		</form>
	);
};
