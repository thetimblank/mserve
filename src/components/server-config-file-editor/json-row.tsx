import { Check, ChevronRight, Copy, Trash } from 'lucide-react';

import { BlurredIp } from '@/components/blurred-ip';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Textarea } from '@/components/ui/textarea';
import { useCopyToClipboard } from '@/hooks/use-copy-to-clipboard';
import { cn } from '@/lib/utils';

import type { JsonColumn, JsonRow } from './types';

/**
 * A checkbox in a cell as tall as a text input, so it lines up with the inputs
 * next to it, with the whole cell as its hit area.
 */
export const CheckboxCell = ({
	checked,
	onCheckedChange,
	disabled,
	ariaLabel,
}: {
	checked: boolean;
	onCheckedChange: (checked: boolean) => void;
	disabled?: boolean;
	ariaLabel: string;
}) => (
	<label
		className={cn(
			'flex h-9 w-full items-center justify-center rounded-md transition-colors',
			disabled ? 'cursor-not-allowed' : 'cursor-pointer hover:bg-secondary/60',
		)}>
		<Checkbox
			checked={checked}
			onCheckedChange={(value) => onCheckedChange(value === true)}
			disabled={disabled}
			aria-label={ariaLabel}
		/>
	</label>
);

const CopyButton = ({ value, label }: { value: string; label: string }) => {
	const { copied, copy } = useCopyToClipboard();
	return (
		<Button
			type='button'
			variant='ghost'
			size='icon'
			aria-label={copied ? 'Copied' : label}
			title={label}
			disabled={!value.trim()}
			onClick={() => copy(value.trim())}>
			{copied ? <Check /> : <Copy />}
		</Button>
	);
};

/** Removal button: an icon with a destructive hover/focus state that keeps its contrast in dark mode. */
const REMOVE_BUTTON_CLASS =
	'text-muted-foreground hover:bg-destructive/10 hover:text-destructive focus-visible:text-destructive focus-visible:ring-destructive/30 dark:hover:bg-red-500/15 dark:hover:text-red-400 dark:focus-visible:text-red-400 dark:focus-visible:ring-red-400/40';

type CellProps = {
	column: JsonColumn;
	row: JsonRow;
	onChange: (key: string, value: string) => void;
	disabled: boolean;
	invalid?: boolean;
	autoFocus?: boolean;
	id?: string;
	/** For cells without a visible label (table cells). */
	ariaLabel?: string;
};

const JsonCell = ({ column, row, onChange, disabled, invalid, autoFocus, id, ariaLabel }: CellProps) => {
	const value = row.values[column.key] ?? '';
	switch (column.kind) {
		case 'boolean':
			return (
				<CheckboxCell
					checked={value.trim().toLowerCase() === 'true'}
					onCheckedChange={(checked) => onChange(column.key, checked ? 'true' : 'false')}
					disabled={disabled}
					ariaLabel={ariaLabel ?? column.tooltip ?? column.label}
				/>
			);
		case 'number':
			return (
				<Input
					id={id}
					type='number'
					value={value}
					onChange={(event) => onChange(column.key, event.target.value)}
					disabled={disabled}
					aria-label={ariaLabel}
				/>
			);
		case 'json':
			return (
				<Textarea
					id={id}
					value={value}
					onChange={(event) => onChange(column.key, event.target.value)}
					disabled={disabled}
					spellCheck={false}
					aria-label={ariaLabel}
					className='min-h-24 font-mono text-xs'
				/>
			);
		default:
			return (
				<Input
					id={id}
					value={value}
					onChange={(event) => onChange(column.key, event.target.value)}
					disabled={disabled}
					placeholder={column.placeholder}
					spellCheck={false}
					autoFocus={autoFocus}
					aria-label={ariaLabel}
					aria-invalid={invalid || undefined}
					className={cn(column.copyable && 'font-mono text-xs')}
				/>
			);
	}
};

export type JsonTableRowProps = {
	row: JsonRow;
	/** Position in the whole file, for labels of unnamed rows. */
	index: number;
	mainColumns: JsonColumn[];
	detailColumns: JsonColumn[];
	isSelectionMode: boolean;
	selected: boolean;
	onSelectedChange: (selected: boolean) => void;
	expanded: boolean;
	onExpandedChange: (expanded: boolean) => void;
	onChange: (key: string, value: string) => void;
	onRemove: () => void;
	disabled: boolean;
	/** An inline error under the row's first column (e.g. an unknown name). */
	error?: string;
	/** Added in this session: an IP the user is typing is not blurred. */
	isNew: boolean;
	/** Has a change saved while the server runs that applies on the next start. */
	pending?: boolean;
	/** banned-ips.json: rows are IPs, blurred unless revealed. */
	isIpList: boolean;
	ipRevealed: boolean;
	autoFocus: boolean;
	columnCount: number;
};

/** One record: its key columns, plus an expandable row with the rest. */
export const JsonTableRow = ({
	row,
	index,
	mainColumns,
	detailColumns,
	isSelectionMode,
	selected,
	onSelectedChange,
	expanded,
	onExpandedChange,
	onChange,
	onRemove,
	disabled,
	error,
	isNew,
	pending = false,
	isIpList,
	ipRevealed,
	autoFocus,
	columnCount,
}: JsonTableRowProps) => {
	const name = (row.values.name ?? '').trim();
	const ipHidden = isIpList && !ipRevealed && !isNew;
	const rowLabel = name || (isIpList ? (ipHidden ? 'this IP ban' : row.values.ip?.trim()) : '') || `row ${index + 1}`;
	const detailsId = `${row.id}-details`;
	const errorId = `${row.id}-error`;

	return (
		<>
			<tr data-row-id={row.id} className={cn('border-t-2', selected && 'bg-accent/20')}>
				{isSelectionMode && (
					<td className='py-2 pl-2 align-top'>
						<CheckboxCell
							checked={selected}
							onCheckedChange={onSelectedChange}
							disabled={disabled}
							ariaLabel={`Select ${rowLabel}`}
						/>
					</td>
				)}
				<td className='py-2 pl-1 align-top'>
					{detailColumns.length > 0 && (
						<Button
							type='button'
							variant='ghost'
							size='icon'
							aria-expanded={expanded}
							aria-controls={expanded ? detailsId : undefined}
							aria-label={`${expanded ? 'Hide' : 'Show'} details for ${rowLabel}`}
							onClick={() => onExpandedChange(!expanded)}>
							<ChevronRight className={cn('transition-transform', expanded && 'rotate-90')} />
						</Button>
					)}
				</td>
				{mainColumns.map((column, columnIndex) => (
					<td key={column.key} className='min-w-0 px-2 py-2 align-top'>
						{column.key === 'ip' && ipHidden ? (
							<div
								className='flex h-9 min-w-0 items-center overflow-hidden rounded-md border-2 border-input px-3 text-sm dark:bg-input/30'
								title='Show IP addresses to edit'>
								<BlurredIp ip={row.values.ip ?? ''} revealed={false} className='truncate' />
							</div>
						) : (
							<JsonCell
								column={column}
								row={row}
								onChange={onChange}
								disabled={disabled}
								invalid={columnIndex === 0 && Boolean(error)}
								autoFocus={columnIndex === 0 && autoFocus}
								ariaLabel={`${column.tooltip ?? column.label}, ${rowLabel}`}
							/>
						)}
						{columnIndex === 0 && pending && <PendingBadge className='mt-1' />}
						{columnIndex === 0 && error && (
							<p id={errorId} role='alert' className='mt-1 text-xs text-destructive dark:text-red-400'>
								{error}
							</p>
						)}
					</td>
				))}
				<td className='py-2 pr-2 text-right align-top'>
					<Button
						type='button'
						variant='ghost'
						size='icon'
						aria-label={`Remove ${rowLabel}`}
						title='Remove'
						onClick={onRemove}
						disabled={disabled}
						className={REMOVE_BUTTON_CLASS}>
						<Trash />
					</Button>
				</td>
			</tr>
			{expanded && detailColumns.length > 0 && (
				<tr id={detailsId} data-row-id={row.id} className={cn(selected && 'bg-accent/20')}>
					<td colSpan={columnCount} className='px-3 pb-3'>
						<div className='grid gap-3 rounded-md bg-secondary/30 p-3 sm:grid-cols-2'>
							{detailColumns.map((column) => {
								const fieldId = `${row.id}-${column.key}`;
								const wide = column.copyable || column.kind === 'json';
								return (
									<div key={column.key} className={cn('min-w-0 space-y-1.5', wide && 'sm:col-span-2')}>
										<Label htmlFor={fieldId} className='text-xs text-muted-foreground'>
											{column.label}
										</Label>
										<div className='flex min-w-0 items-center gap-1'>
											<JsonCell
												column={column}
												row={row}
												onChange={onChange}
												disabled={disabled}
												id={fieldId}
												ariaLabel={column.kind === 'boolean' ? column.label : undefined}
											/>
											{column.copyable && (
												<CopyButton value={row.values[column.key] ?? ''} label={`Copy ${column.label}`} />
											)}
										</div>
									</div>
								);
							})}
						</div>
					</td>
				</tr>
			)}
		</>
	);
};
