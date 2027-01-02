import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import type { Server } from '@/data/servers';
import { createDefaultNetwork } from '@/lib/network-schema';
import { NetworkCanvas } from './NetworkCanvas';

// The menu needs the app's providers; the node itself is what's under test.
vi.mock('./ServerNodeMenu', () => ({
	ServerNodeMenu: ({ children }: { children: React.ReactNode }) => children,
}));

const server = (id: string): Server =>
	({ id, name: id, status: 'offline', stats: {}, provider: { name: 'paper' } }) as unknown as Server;

describe('NetworkCanvas', () => {
	it('numbers the try list without the backends left out of it (BUG-107)', () => {
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				unobserve() {}
				disconnect() {}
			},
		);
		const members = ['lobby', 'creative', 'survival'].map((serverId, tryIndex) => ({
			serverId,
			host: '127.0.0.1',
			port: 25566 + tryIndex,
			inTry: serverId !== 'creative',
			tryIndex,
		}));

		render(
			<NetworkCanvas
				network={{ ...createDefaultNetwork('Net'), members }}
				servers={members.map((member) => server(member.serverId))}
				diagnostics={[]}
				selectedServerId={null}
				onSelectServer={vi.fn()}
				onLayoutChange={vi.fn()}
				onRemoveMember={vi.fn()}
				onRemoveProxy={vi.fn()}
				onAutoLayout={vi.fn()}
			/>,
		);

		expect(screen.getAllByText(/^try #/).map((badge) => badge.textContent)).toEqual(['try #1', 'try #2']);
		vi.unstubAllGlobals();
	});
});
