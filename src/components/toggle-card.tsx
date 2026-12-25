/**
 * A card with one on/off choice: title and a short description on the left,
 * the checkbox on the right, and a background that shows whether it is on.
 * Clicking anywhere on the card toggles it, except on the `titleAddon` (a help
 * button) and the `children` (their own controls). Keyboard focus stays on the
 * checkbox. Content that only applies while it's on (a duration picker) goes in
 * `children` and shows under the description when checked.
 *
 *   <ToggleCard id='auto-restart' title='Restart after a crash'
 *     description='…' checked={on} onCheckedChange={setOn}
 *     titleAddon={<HelpButton topic='auto-restart' />} />
 */
import * as React from 'react';
import { AnimatePresence, m } from 'motion/react';

import { Checkbox } from '@/components/ui/checkbox';
import { TOGGLE_OFF_SURFACE, TOGGLE_ON_SURFACE } from '@/lib/toggle-surface';
import { cn } from '@/lib/utils';

type ToggleCardProps = {
	id: string;
	title: React.ReactNode;
	description?: React.ReactNode;
	checked: boolean;
	onCheckedChange: (checked: boolean) => void;
	/** Rendered next to the title, outside the click target (a HelpButton). */
	titleAddon?: React.ReactNode;
	disabled?: boolean;
	className?: string;
	/** Shown under the description while checked. */
	children?: React.ReactNode;
};

// Marks the regions whose clicks must not reach the card's toggle handler.
const IGNORE_SELECTOR = '[data-toggle-card-ignore]';

/**
 * Whether a click on `target` should toggle the card. The checkbox and the
 * labels toggle it themselves (a label click re-dispatches a click on the
 * checkbox), and the addon and children own their clicks.
 */
const isCardToggleTarget = (target: EventTarget | null, card: HTMLElement): boolean => {
	// React events bubble through the component tree, so a click inside a portaled
	// popup (the help dialog, a select list) reaches here too: only DOM clicks count.
	if (!(target instanceof Element) || !card.contains(target)) return false;
	const blocked = target.closest(`${IGNORE_SELECTOR}, label, button, input, a, select, textarea`);
	return blocked === null || !card.contains(blocked);
};

const reveal = {
	initial: { height: 0, opacity: 0 },
	animate: { height: 'auto', opacity: 1 },
	exit: { height: 0, opacity: 0 },
	transition: { type: 'spring', duration: 0.2, bounce: 0 },
} as const;

export const ToggleCard: React.FC<ToggleCardProps> = ({
	id,
	title,
	description,
	checked,
	onCheckedChange,
	titleAddon,
	disabled,
	className,
	children,
}) => (
	// The whole card is a pointer shortcut for the checkbox; keyboard and
	// screen-reader users already have the checkbox, so this stays out of the
	// tab order.
	<div
		data-slot='toggle-card'
		data-state={checked ? 'checked' : 'unchecked'}
		onClick={(event) => {
			if (disabled || !isCardToggleTarget(event.target, event.currentTarget)) return;
			// Dragging to select the description text can end on the card background.
			if (window.getSelection()?.toString()) return;
			onCheckedChange(!checked);
		}}
		className={cn(
			'rounded-2xl border-2 p-4 transition-colors',
			checked ? TOGGLE_ON_SURFACE : TOGGLE_OFF_SURFACE,
			disabled ? 'cursor-not-allowed' : 'cursor-pointer',
			className,
		)}>
		<div className='flex items-start gap-4'>
			<div className='min-w-0 flex-1'>
				<div className='flex items-center gap-1.5'>
					<label
						id={`${id}-title`}
						htmlFor={id}
						className={cn('font-semibold leading-snug', disabled ? 'cursor-not-allowed' : 'cursor-pointer')}>
						{title}
					</label>
					{titleAddon && (
						<span data-toggle-card-ignore='' className='inline-flex cursor-default'>
							{titleAddon}
						</span>
					)}
				</div>
				{description && (
					<label
						id={`${id}-description`}
						htmlFor={id}
						className={cn(
							'mt-0.5 block text-sm text-muted-foreground',
							disabled ? 'cursor-not-allowed' : 'cursor-pointer',
						)}>
						{description}
					</label>
				)}
			</div>
			<Checkbox
				id={id}
				aria-labelledby={`${id}-title`}
				aria-describedby={description ? `${id}-description` : undefined}
				className='mt-1 size-5'
				checked={checked}
				disabled={disabled}
				onCheckedChange={(next) => onCheckedChange(next === true)}
			/>
		</div>
		{children && (
			<AnimatePresence initial={false}>
				{checked && (
					<m.div {...reveal} className='overflow-hidden'>
						<div data-toggle-card-ignore='' className='cursor-default pt-4'>
							{children}
						</div>
					</m.div>
				)}
			</AnimatePresence>
		)}
	</div>
);
