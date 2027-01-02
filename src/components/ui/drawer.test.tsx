import { describe, expect, it, vi } from 'vitest';
import { render } from '@testing-library/react';
import { Drawer, DrawerContent, DrawerDescription, DrawerTitle } from './drawer';

describe('Drawer', () => {
	// React reports each missing ref once per file, so keep this the first render here.
	it('opens without a ref warning (BUG-130)', () => {
		const error = vi.spyOn(console, 'error');
		render(
			<Drawer open>
				<DrawerContent>
					<DrawerTitle>Settings</DrawerTitle>
					<DrawerDescription>Options</DrawerDescription>
				</DrawerContent>
			</Drawer>,
		);
		expect(error).not.toHaveBeenCalled();
		error.mockRestore();
	});
});
