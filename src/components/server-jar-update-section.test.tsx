import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import type { Server } from '@/data/servers';
import type { useServerUpdates } from '@/data/server-updates';
import type { Provider } from '@/lib/mserve-schema';
import { createProvider } from '@/lib/server-provider';
import ServerJarUpdateSection from './server-jar-update-section';

type Entry = ReturnType<ReturnType<typeof useServerUpdates>['getEntry']>;
const updates = vi.hoisted(() => ({ entry: { status: 'idle' } as unknown }));

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => undefined) }));
vi.mock('@/data/servers', () => ({
	useServers: () => ({ updateServer: vi.fn() }),
	isStoppedStatus: () => true,
}));
vi.mock('@/data/server-updates', () => ({
	useServerUpdates: () => ({ getEntry: () => updates.entry, checkServer: vi.fn() }),
}));

const paper = createProvider('paper', { minecraft_version: '1.21.4', provider_version: '100' });
const UNKNOWN: Entry = {
	status: 'result',
	check: { status: 'unsupported', reason: "Can't compare." },
	checkedAt: 1,
};

const renderSection = (entry: Entry, provider: Provider = paper) => {
	updates.entry = entry;
	return render(
		<ServerJarUpdateSection server={{ id: 's1', status: 'offline', provider } as Server} disabled={false} />,
	);
};

describe('ServerJarUpdateSection', () => {
	// BUG-055: everything without a comparable result read "Checking".
	it.each<[string, Entry]>([
		["a check that can't compare", UNKNOWN],
		['a failed check', { status: 'error', error: 'Offline.', checkedAt: 1 }],
		['no check yet', { status: 'idle' }],
	])('shows the stored version after %s', (_name, entry) => {
		renderSection(entry);
		expect(screen.getByText('1.21.4 (build 100)')).toBeInTheDocument();
		expect(screen.queryByText('Checking')).not.toBeInTheDocument();
	});

	it('shows a dash when no version is stored', () => {
		const { unmount } = renderSection(UNKNOWN, createProvider('vanilla'));
		expect(screen.getByText('–')).toBeInTheDocument();
		unmount();

		renderSection(UNKNOWN, createProvider('bungeecord'));
		expect(screen.getByText('–')).toBeInTheDocument();
	});

	it('shows "Checking" only while a check is running', () => {
		renderSection({ status: 'checking' });
		expect(screen.getByText('Checking')).toBeInTheDocument();
	});
});
