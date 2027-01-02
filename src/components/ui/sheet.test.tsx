import { describe, expect, it, vi } from 'vitest';
import { render } from '@testing-library/react';
import { Sheet, SheetContent, SheetDescription, SheetTitle } from './sheet';

describe('Sheet', () => {
	// React reports each missing ref once per file, so keep this the first render here.
	it('opens without a ref warning (BUG-130)', () => {
		const error = vi.spyOn(console, 'error');
		render(
			<Sheet open>
				<SheetContent>
					<SheetTitle>Settings</SheetTitle>
					<SheetDescription>Options</SheetDescription>
				</SheetContent>
			</Sheet>,
		);
		expect(error).not.toHaveBeenCalled();
		error.mockRestore();
	});
});
