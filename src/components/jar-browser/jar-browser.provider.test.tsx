import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import JarBrowser from './jar-browser';

const entry = (provider: string, version: string, stability = 'stable') => ({
	provider,
	tab: 'plugin',
	version,
	minecraftVersion: version,
	stability,
});

const wanted = (id: string, stability: 'stable' | 'unstable' = 'stable') => ({
	id,
	tab: 'plugin' as const,
	providerId: 'paper' as const,
	provider: 'Paper',
	providerDescription: '',
	version: id,
	minecraftVersion: id,
	stability,
});

describe('JarBrowser locked to a provider', () => {
	it('lists only that provider, without tabs, and tags the newest stable version', async () => {
		mockInvoke('list_provider_versions', () => [
			entry('paper', '1.21.11'),
			entry('paper', '1.21.10'),
			entry('folia', '1.21.8'),
		]);
		render(<JarBrowser provider='paper' selectedRowId={null} onSelectRow={vi.fn()} onLoadError={vi.fn()} />);
		await waitFor(() => expect(screen.queryByText('Loading versions...')).toBeNull());

		expect(invokeMock).toHaveBeenCalledWith('list_provider_versions', {
			payload: { tab: 'plugin', includeUnstable: false },
		});
		expect(screen.queryByLabelText('Proxies')).toBeNull();
		expect(screen.getByText('1.21.11')).toBeInTheDocument();
		expect(screen.getByText('1.21.10')).toBeInTheDocument();
		expect(screen.queryByText('1.21.8')).toBeNull();
		expect(screen.getAllByText('Latest')).toHaveLength(1);
		expect(screen.getByText('1.21.11').parentElement).toHaveTextContent('Latest');
	});

	it('preselects the row that produced the downloaded jar, even if Java filters would hide it', async () => {
		mockInvoke('list_provider_versions', () => [entry('paper', '1.21.11'), entry('paper', '1.16.5')]);
		const onSelectRow = vi.fn();
		render(
			<JarBrowser
				provider='paper'
				installedMajors={[8]}
				selectedRowId={null}
				preselectRow={wanted('paper-stable-1.21.11')}
				onSelectRow={onSelectRow}
				onLoadError={vi.fn()}
			/>,
		);
		await waitFor(() => expect(screen.queryByText('Loading versions...')).toBeNull());

		expect(onSelectRow).toHaveBeenLastCalledWith(expect.objectContaining({ id: 'paper-stable-1.21.11' }));
		// Java 8 can't run 1.21.11, which the default filter would hide.
		expect(screen.getByText('1.21.11')).toBeInTheDocument();
	});

	it('loads unstable builds up front when the preselected row is one', async () => {
		mockInvoke('list_provider_versions', (args) => {
			const { includeUnstable } = (args as { payload: { includeUnstable: boolean } }).payload;
			return [entry('paper', '1.21.11'), ...(includeUnstable ? [entry('paper', '1.22-pre1', 'unstable')] : [])];
		});
		const onSelectRow = vi.fn();
		render(
			<JarBrowser
				provider='paper'
				selectedRowId={null}
				preselectRow={wanted('paper-unstable-1.22-pre1', 'unstable')}
				onSelectRow={onSelectRow}
				onLoadError={vi.fn()}
			/>,
		);
		await waitFor(() => expect(screen.queryByText('Loading versions...')).toBeNull());

		expect(invokeMock).toHaveBeenCalledWith('list_provider_versions', {
			payload: { tab: 'plugin', includeUnstable: true },
		});
		expect(onSelectRow).toHaveBeenLastCalledWith(expect.objectContaining({ id: 'paper-unstable-1.22-pre1' }));
		expect(screen.getByText('1.22-pre1')).toBeInTheDocument();
	});

	it('selects nothing when the preselected row is no longer listed', async () => {
		mockInvoke('list_provider_versions', () => [entry('paper', '1.21.11')]);
		const onSelectRow = vi.fn();
		render(
			<JarBrowser
				provider='paper'
				selectedRowId={null}
				preselectRow={wanted('paper-stable-1.0')}
				onSelectRow={onSelectRow}
				onLoadError={vi.fn()}
			/>,
		);
		await waitFor(() => expect(screen.queryByText('Loading versions...')).toBeNull());
		expect(onSelectRow).not.toHaveBeenCalledWith(expect.objectContaining({ id: expect.any(String) }));
	});
});
