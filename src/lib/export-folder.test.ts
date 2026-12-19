import { describe, expect, it, vi } from 'vitest';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { folderDisplayName, getDefaultExportDir, isExportFolderMissingError } from './export-folder';

describe('folderDisplayName', () => {
	it.each([
		['C:\\Users\\you\\Downloads', 'Downloads'],
		['C:\\Users\\you\\Downloads\\', 'Downloads'],
		['/home/you/Téléchargements/', 'Téléchargements'],
		['/home/you/Exports//', 'Exports'],
		['D:\\', 'D:'],
		['/', '/'],
	])('names %s as %s', (path, name) => {
		expect(folderDisplayName(path)).toBe(name);
	});
});

describe('isExportFolderMissingError', () => {
	it('matches the backend message for a missing folder only', () => {
		expect(
			isExportFolderMissingError('The export folder does not exist: D:\\gone. Choose another one in Settings.'),
		).toBe(true);
		expect(isExportFolderMissingError('World folder not found.')).toBe(false);
	});
});

// The answer is cached for the module's lifetime, so the failure case runs
// first (a failure is not cached) and the success case last.
describe('getDefaultExportDir', () => {
	it('asks again after a failure', async () => {
		const handler = vi
			.fn<() => string>()
			.mockImplementationOnce(() => {
				throw new Error('nope');
			})
			.mockImplementation(() => '  /home/you/Downloads \n');
		mockInvoke('get_default_export_dir', handler);

		await expect(getDefaultExportDir()).rejects.toThrow('nope');
		expect(await getDefaultExportDir()).toBe('/home/you/Downloads');
	});

	it('answers from the cache once it has an answer', async () => {
		expect(await getDefaultExportDir()).toBe('/home/you/Downloads');
		expect(invokeMock.mock.calls.filter(([command]) => command === 'get_default_export_dir')).toHaveLength(0);
	});
});
