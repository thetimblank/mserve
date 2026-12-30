import { renderHook, waitFor } from '@testing-library/react';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { getManagedServerConfigFileDefinitions } from '@/lib/server-config-files';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

const { toastMock } = vi.hoisted(() => ({
	toastMock: Object.assign(vi.fn(), { dismiss: vi.fn(), success: vi.fn(), warning: vi.fn(), error: vi.fn() }),
}));

vi.mock('sonner', () => ({ toast: toastMock }));

import { useManagedConfigFile } from './use-managed-config-file';

const [definition] = getManagedServerConfigFileDefinitions('plugin', 'paper');

type Props = { edited: string; isDirty: boolean; disabled: boolean };

/** An editor whose state is the text `edited`; changing it is an edit, which auto-saves. */
const renderEditorHook = async (initial: Partial<Props> = {}) => {
	const applyContent = vi.fn();
	const hook = renderHook(
		({ edited, isDirty, disabled }: Props) =>
			useManagedConfigFile({
				serverDirectory: 'C:/servers/Survival',
				definition,
				disabled,
				applyContent,
				buildContent: () => {
					if (edited === 'invalid') throw new Error('Line 1 is not valid YAML.');
					return edited;
				},
				isDirty,
				snapshot: edited,
			}),
		{ initialProps: { edited: 'loaded', isDirty: false, disabled: false, ...initial } },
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

	it('does not save on load', async () => {
		await renderEditorHook();
		expect(writtenPayloads()).toEqual([]);
	});

	it('reports a save the backend refused because the server just started, and keeps the edit (BUG-043)', async () => {
		const refusal = 'Stop the server before changing server.properties.';
		mockInvoke('write_managed_server_config_file', () => Promise.reject(refusal));
		const { result, rerender, applyContent } = await renderEditorHook();

		rerender({ edited: 'edited', isDirty: true, disabled: false });

		await waitFor(() => expect(toastMock.error).toHaveBeenCalledWith(refusal));
		expect(result.current.status).toBe('failed');
		expect(result.current.error).toBe(refusal);
		expect(toastMock.success).not.toHaveBeenCalled();
		expect(applyContent.mock.calls).toEqual([['loaded', 'load']]);
		// Not retried until the next edit.
		expect(writtenPayloads()).toHaveLength(1);
	});

	it('saves a change staged while the server runs quietly, and shows the staged values', async () => {
		mockInvoke('write_managed_server_config_file', () => ({
			fileName: definition.fileName,
			content: 'staged',
			staged: true,
		}));
		const { result, rerender, applyContent } = await renderEditorHook();

		rerender({ edited: 'edited', isDirty: true, disabled: false });

		await waitFor(() => expect(applyContent).toHaveBeenLastCalledWith('staged', 'save'));
		await waitFor(() => expect(result.current.status).toBe('saved'));
		expect(toastMock.success).not.toHaveBeenCalled();
	});

	it('sends the text the editor loaded, so the backend can tell an edit from an old value (BUG-071)', async () => {
		mockInvoke('write_managed_server_config_file', (args) => ({
			fileName: definition.fileName,
			content: (args as { payload: { content: string } }).payload.content,
		}));
		const { rerender } = await renderEditorHook();

		rerender({ edited: 'first', isDirty: true, disabled: false });
		await waitFor(() => expect(writtenPayloads()).toHaveLength(1));
		rerender({ edited: 'second', isDirty: true, disabled: false });
		await waitFor(() => expect(writtenPayloads()).toHaveLength(2));

		expect(writtenPayloads()).toEqual([
			expect.objectContaining({ content: 'first', loadedContent: 'loaded' }),
			expect.objectContaining({ content: 'second', loadedContent: 'first' }),
		]);
	});

	it('keeps an edit made while a save runs, and saves it next', async () => {
		let finishFirst: (value: unknown) => void = () => {};
		mockInvoke('write_managed_server_config_file', (args) => {
			const content = (args as { payload: { content: string } }).payload.content;
			if (content === 'first') return new Promise((resolve) => (finishFirst = resolve));
			return { fileName: definition.fileName, content };
		});
		const { rerender, applyContent } = await renderEditorHook();

		rerender({ edited: 'first', isDirty: true, disabled: false });
		await waitFor(() => expect(writtenPayloads()).toHaveLength(1));
		rerender({ edited: 'first and more', isDirty: true, disabled: false });
		finishFirst({ fileName: definition.fileName, content: 'first' });

		await waitFor(() => expect(writtenPayloads()).toHaveLength(2));
		// The first save's result didn't overwrite what was typed since.
		expect(applyContent).not.toHaveBeenCalledWith('first', 'save');
		expect(writtenPayloads()[1]).toEqual(
			expect.objectContaining({ content: 'first and more', loadedContent: 'first' }),
		);
		await waitFor(() => expect(applyContent).toHaveBeenLastCalledWith('first and more', 'save'));
	});

	it('compares an edit made while a save runs with what it sent, not with what the save picked up from disk (BUG-088)', async () => {
		let finishFirst: (value: unknown) => void = () => {};
		mockInvoke('write_managed_server_config_file', (args) => {
			const content = (args as { payload: { content: string } }).payload.content;
			if (content === 'first') return new Promise((resolve) => (finishFirst = resolve));
			return { fileName: definition.fileName, content };
		});
		const { rerender } = await renderEditorHook();

		rerender({ edited: 'first', isDirty: true, disabled: false });
		await waitFor(() => expect(writtenPayloads()).toHaveLength(1));
		rerender({ edited: 'first and more', isDirty: true, disabled: false });
		finishFirst({ fileName: definition.fileName, content: 'first, with a port from disk' });

		await waitFor(() => expect(writtenPayloads()).toHaveLength(2));
		expect(writtenPayloads()[1]).toEqual(
			expect.objectContaining({ content: 'first and more', loadedContent: 'first' }),
		);
	});

	it('holds an invalid edit, and says it was not saved when the editor closes with it', async () => {
		const { result, rerender, unmount } = await renderEditorHook();

		rerender({ edited: 'invalid', isDirty: true, disabled: false });

		await waitFor(() => expect(result.current.status).toBe('failed'));
		expect(result.current.error).toBe('Line 1 is not valid YAML.');
		expect(toastMock.error).not.toHaveBeenCalled();
		expect(writtenPayloads()).toEqual([]);

		unmount();
		expect(toastMock.error).toHaveBeenCalledWith(
			`${definition.title} was not saved. Line 1 is not valid YAML.`,
		);
	});
});
