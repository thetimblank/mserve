import { beforeEach, describe, expect, it } from 'vitest';
import { act, renderHook } from '@testing-library/react';
import { usePersistedBoolean } from './use-persisted-boolean';

const KEY = 'mserve.test-flag.v1';

describe('usePersistedBoolean', () => {
	beforeEach(() => localStorage.removeItem(KEY));

	it('starts at the initial value when nothing is stored', () => {
		const { result } = renderHook(() => usePersistedBoolean(KEY, false));
		expect(result.current[0]).toBe(false);
	});

	it('remembers the value across mounts', () => {
		const first = renderHook(() => usePersistedBoolean(KEY, false));
		act(() => first.result.current[1]((value) => !value));
		expect(first.result.current[0]).toBe(true);
		first.unmount();

		const second = renderHook(() => usePersistedBoolean(KEY, false));
		expect(second.result.current[0]).toBe(true);
	});

	it('ignores a stored value that is not a boolean', () => {
		localStorage.setItem(KEY, '"yes"');
		const { result } = renderHook(() => usePersistedBoolean(KEY, true));
		expect(result.current[0]).toBe(true);
	});
});
