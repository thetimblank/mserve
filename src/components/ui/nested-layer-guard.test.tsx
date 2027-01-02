import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { openMenu } from '@/test/radix-menu';
import { AlertDialog, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from './alert-dialog';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from './dropdown-menu';
import { Sheet, SheetContent, SheetDescription, SheetTitle } from './sheet';

const Body = () => (
	<>
		<input aria-label='Name' />
		<DropdownMenu>
			<DropdownMenuTrigger>Sort</DropdownMenuTrigger>
			<DropdownMenuContent>
				<DropdownMenuItem>Name</DropdownMenuItem>
			</DropdownMenuContent>
		</DropdownMenu>
	</>
);

// Radix attaches its outside-pointer listener on the next tick.
const tick = () => new Promise((resolve) => setTimeout(resolve, 10));

/** A press on another control while the menu is open, as a real webview delivers it. */
const clickAwayFromMenu = async () => {
	const input = screen.getByRole('textbox', { hidden: true });
	openMenu(screen.getByRole('button', { name: 'Sort' }));
	await tick();
	// The open menu sets `pointer-events: none` on the overlay content, so the press
	// lands on the body and only the release and click reach the input.
	fireEvent.pointerDown(document.body);
	fireEvent.mouseDown(document.body);
	await waitFor(() => expect(screen.queryByRole('menu')).toBeNull());
	fireEvent.pointerUp(input);
	fireEvent.mouseUp(input);
	fireEvent.click(input);
	await tick();
};

const clickOutside = async () => {
	await tick();
	fireEvent.pointerDown(document.body);
	fireEvent.mouseDown(document.body);
	fireEvent.pointerUp(document.body);
	fireEvent.mouseUp(document.body);
	fireEvent.click(document.body);
	await tick();
};

const renderSheet = () => {
	const onOpenChange = vi.fn();
	render(
		<Sheet open onOpenChange={onOpenChange}>
			<SheetContent>
				<SheetTitle>Settings</SheetTitle>
				<SheetDescription>Options</SheetDescription>
				<Body />
			</SheetContent>
		</Sheet>,
	);
	return onOpenChange;
};

describe('a dropdown inside an overlay', () => {
	it('closes only the dropdown, not the sheet, on click-away (BUG-103)', async () => {
		const onOpenChange = renderSheet();
		await clickAwayFromMenu();
		expect(onOpenChange).not.toHaveBeenCalled();
		expect(screen.getByRole('dialog')).toBeInTheDocument();
	});

	it('still lets an outside click close the sheet with no dropdown open', async () => {
		const onOpenChange = renderSheet();
		await clickOutside();
		await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
	});

	// Radix's AlertDialog never closes on an outside press, so it needs no guard (BUG-103).
	it('leaves an alert dialog open, with and without a dropdown', async () => {
		const onOpenChange = vi.fn();
		render(
			<AlertDialog open onOpenChange={onOpenChange}>
				<AlertDialogContent>
					<AlertDialogTitle>Delete?</AlertDialogTitle>
					<AlertDialogDescription>This cannot be undone.</AlertDialogDescription>
					<Body />
				</AlertDialogContent>
			</AlertDialog>,
		);
		await clickAwayFromMenu();
		await clickOutside();
		expect(onOpenChange).not.toHaveBeenCalled();
		expect(screen.getByRole('alertdialog')).toBeInTheDocument();
	});
});
