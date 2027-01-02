import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';
import { openMenu } from '@/test/radix-menu';
import { AlertDialog, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from './alert-dialog';
import { Drawer, DrawerContent, DrawerDescription, DrawerTitle } from './drawer';
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from './dropdown-menu';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from './select';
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

const renderDrawer = () => {
	const onOpenChange = vi.fn();
	render(
		<Drawer open onOpenChange={onOpenChange} direction='right'>
			<DrawerContent>
				<DrawerTitle>Settings</DrawerTitle>
				<DrawerDescription>Options</DrawerDescription>
				<input aria-label='Name' />
				<Select defaultValue='smart'>
					<SelectTrigger aria-label='Policy'>
						<SelectValue />
					</SelectTrigger>
					<SelectContent>
						<SelectItem value='smart'>Smart</SelectItem>
						<SelectItem value='simple'>Simple</SelectItem>
					</SelectContent>
				</Select>
			</DrawerContent>
		</Drawer>,
	);
	return onOpenChange;
};

const overlay = () => document.querySelector('[data-slot="drawer-overlay"]') as HTMLElement;

const openSelect = async () => {
	await tick();
	fireEvent.keyDown(screen.getByRole('combobox', { name: 'Policy' }), { key: 'Enter' });
	screen.getByRole('listbox');
	await tick();
};

describe('a select inside a drawer', () => {
	// jsdom lacks both: Radix Select scrolls to its value, and vaul captures the pointer.
	beforeAll(() => {
		Element.prototype.scrollIntoView = vi.fn();
		Element.prototype.setPointerCapture = vi.fn();
	});
	afterAll(() => {
		delete (Element.prototype as Partial<Element>).scrollIntoView;
		delete (Element.prototype as Partial<Element>).setPointerCapture;
	});

	it('closes only the select, not the drawer, on click-away (BUG-129)', async () => {
		const onOpenChange = renderDrawer();
		const input = screen.getByRole('textbox');
		await openSelect();
		// The drawer content has `pointer-events: none` now, so the press falls through to
		// the overlay and only the release and click reach the input.
		fireEvent.pointerDown(overlay());
		fireEvent.mouseDown(overlay());
		await waitFor(() => expect(screen.queryByRole('listbox')).toBeNull());
		fireEvent.pointerUp(input);
		fireEvent.mouseUp(input);
		fireEvent.click(input);
		await tick();
		expect(onOpenChange).not.toHaveBeenCalled();
		expect(screen.getByRole('dialog')).toBeInTheDocument();
	});

	it('still closes the drawer on a click outside, also after the select was used', async () => {
		const onOpenChange = renderDrawer();
		await openSelect();
		fireEvent.keyDown(screen.getByRole('listbox'), { key: 'Escape' });
		await waitFor(() => expect(screen.queryByRole('listbox')).toBeNull());
		expect(onOpenChange).not.toHaveBeenCalled();
		fireEvent.pointerDown(overlay());
		fireEvent.mouseDown(overlay());
		fireEvent.pointerUp(overlay());
		fireEvent.mouseUp(overlay());
		fireEvent.click(overlay());
		await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
	});

	it('still closes the drawer on Escape', async () => {
		const onOpenChange = renderDrawer();
		await tick();
		fireEvent.keyDown(screen.getByRole('textbox'), { key: 'Escape' });
		await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
	});

	it('still closes the drawer when dragged away', async () => {
		const onOpenChange = renderDrawer();
		const drawer = screen.getByRole('dialog');
		// jsdom computes no transform, which vaul reads while dragging and again on release.
		drawer.style.transform = 'none';
		await tick();
		fireEvent.pointerDown(drawer, { clientX: 0, clientY: 0 });
		fireEvent.pointerMove(drawer, { clientX: 50, clientY: 0 });
		fireEvent.pointerMove(drawer, { clientX: 300, clientY: 0 });
		await tick();
		// The form a browser computes the drag position in.
		drawer.style.transform = 'matrix(1, 0, 0, 1, 300, 0)';
		fireEvent.pointerUp(drawer, { clientX: 300, clientY: 0 });
		await waitFor(() => expect(onOpenChange).toHaveBeenCalledWith(false));
	});
});
