import { act, renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

const { toastMock } = vi.hoisted(() => ({
	toastMock: Object.assign(vi.fn(), { dismiss: vi.fn(), success: vi.fn(), warning: vi.fn(), error: vi.fn() }),
}));

vi.mock('sonner', () => ({ toast: toastMock }));

import { useManagedConfigFile } from './use-managed-config-file';

const [definition] = getManagedServerConfigFileDefinitions('plugin', 'paper');

const renderEditorHook = async (edited: string) => {
	const applyContent = vi.fn();
	const hook = renderHook(
		({ disabled }: { disabled: boolean }) =>
			useManagedConfigFile({
				serverDirectory: 'C:/servers/Survival',
				definition,
				disabled,
				applyContent,
				buildContent: () => edited,
				isDirty: true,
				resetValues: () => {},
			}),
		{ initialProps: { disabled: false } },
	);
	await waitFor(() => expect(hook.result.current.isLoading).toBe(false));
	return { ...hook, applyContent };
};

const writtenPayloads = () =>
	invokeMock.mock.calls
		.filter(([command]) => command === 'write_managed_server_config_file')
		.map(([, args]) => args?.payload);

describe('useManagedConfigFile', () => {
	beforeEach(() => {
		vi.clearAllMocks();
		mockInvoke('read_managed_server_config_file', () => ({ fileName: definition.fileName, content: 'loaded' }));
	});

	it('reports a save the backend refused because the server just started, and keeps the edit (BUG-043)', async () => {
		const refusal = 'Stop the server before changing server.properties.';
		mockInvoke('write_managed_server_config_file', () => Promise.reject(refusal));
		const { result, rerender, applyContent } = await renderEditorHook('edited');
		const saveBeforeStart = result.current.save;
		rerender({ disabled: true });

		await act(() => saveBeforeStart());

		// The locked editor's inline error sits under the "must be offline" notice.
		expect(toastMock.error).toHaveBeenCalledWith(refusal);
		expect(toastMock.success).not.toHaveBeenCalled();
		expect(applyContent.mock.calls).toEqual([['loaded']]);
	});

	it('says a save staged while the server runs applies on the next start', async () => {
		mockInvoke('write_managed_server_config_file', () => ({
			fileName: definition.fileName,
			content: 'staged',
			staged: true,
		}));
		const { result, applyContent } = await renderEditorHook('edited');

		await act(() => result.current.save());

		expect(toastMock.success).toHaveBeenCalledWith('Saved. Applies on the next start.');
		// The editor shows the staged values, as the backend returns them.
		expect(applyContent).toHaveBeenLastCalledWith('staged');
	});

	it('sends the text the editor loaded, so the backend can tell an edit from an old value (BUG-071)', async () => {
		mockInvoke('write_managed_server_config_file', () => ({ fileName: definition.fileName, content: 'saved' }));
		const { result } = await renderEditorHook('edited');

		await act(() => result.current.save());
		await act(() => result.current.save());

		expect(writtenPayloads()).toEqual([
			expect.objectContaining({ content: 'edited', loadedContent: 'loaded' }),
			expect.objectContaining({ content: 'edited', loadedContent: 'saved' }),
		]);
	});
});
