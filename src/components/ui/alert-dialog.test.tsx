import { describe, expect, it, vi } from 'vitest';
import { render } from '@testing-library/react';
import { AlertDialog, AlertDialogContent, AlertDialogDescription, AlertDialogTitle } from './alert-dialog';

describe('AlertDialog', () => {
	// React reports each missing ref once per file, so keep this the first render here.
	it('opens without a ref warning (BUG-122)', () => {
		const error = vi.spyOn(console, 'error');
		render(
			<AlertDialog open>
				<AlertDialogContent>
					<AlertDialogTitle>Delete?</AlertDialogTitle>
					<AlertDialogDescription>This cannot be undone.</AlertDialogDescription>
				</AlertDialogContent>
			</AlertDialog>,
		);
		expect(error).not.toHaveBeenCalled();
		error.mockRestore();
	});
});
