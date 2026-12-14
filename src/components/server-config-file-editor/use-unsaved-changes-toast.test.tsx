import { renderHook } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

const { toastMock } = vi.hoisted(() => ({
	toastMock: Object.assign(vi.fn(), { dismiss: vi.fn() }),
}));

vi.mock('sonner', () => ({ toast: toastMock }));

import { useUnsavedChangesToast } from './use-unsaved-changes-toast';

type HookProps = { toastId: string; isDirty: boolean; isLocked?: boolean };

const renderToastHook = (initialProps: HookProps) =>
	renderHook(
		({ toastId, isDirty, isLocked = false }: HookProps) =>
			useUnsavedChangesToast({
				toastId,
				isDirty,
				isLocked,
				isSaving: false,
				onReset: () => {},
				onSave: async () => {},
			}),
		{ initialProps },
	);

describe('useUnsavedChangesToast', () => {
	beforeEach(() => {
		toastMock.mockClear();
		toastMock.dismiss.mockClear();
	});

	it('dismisses the unsaved-changes toast when the editor unmounts', () => {
		const { unmount } = renderToastHook({ toastId: 'config:server.properties', isDirty: true });
		expect(toastMock).toHaveBeenCalledTimes(1);
		expect(toastMock.dismiss).not.toHaveBeenCalled();

		unmount();

		expect(toastMock.dismiss).toHaveBeenCalledWith('config:server.properties');
	});

	it('dismisses the old toast when the toast id changes', () => {
		const { rerender } = renderToastHook({ toastId: 'config:a', isDirty: true });

		rerender({ toastId: 'config:b', isDirty: true });

		expect(toastMock.dismiss).toHaveBeenCalledWith('config:a');
	});

	it('dismisses the toast and does not show it again once the editor locks', () => {
		const { rerender } = renderToastHook({ toastId: 'config:a', isDirty: true });
		expect(toastMock).toHaveBeenCalledTimes(1);

		rerender({ toastId: 'config:a', isDirty: true, isLocked: true });

		expect(toastMock.dismiss).toHaveBeenCalledWith('config:a');
		expect(toastMock).toHaveBeenCalledTimes(1);
	});
});
