import { describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import { MemoryRouter } from 'react-router-dom';

import type { Server } from '@/data/servers';
import type { PlayitAccount } from '@/hooks/use-playit-account';

import type { ServerTunnel } from './hooks/use-server-tunnel';
import { NetworkSettingsSection } from './network-settings-section';

vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const tunnelState: { current: ServerTunnel } = { current: undefined as unknown as ServerTunnel };
const accountState: { current: PlayitAccount } = { current: undefined as unknown as PlayitAccount };

vi.mock('@/hooks/use-playit-account', () => ({ usePlayitAccount: () => accountState.current }));
vi.mock('./hooks/use-server-tunnel', () => ({ useServerTunnel: () => tunnelState.current }));
vi.mock('./hooks/use-server-upnp', () => ({
	useServerUpnp: () => ({
		enabled: false,
		status: 'disabled',
		address: null,
		error: null,
		busy: false,
		setEnabled: vi.fn(),
	}),
}));

const makeTunnel = (overrides: Partial<ServerTunnel> = {}): ServerTunnel => ({
	enabled: false,
	status: 'disabled',
	address: null,
	error: null,
	message: null,
	busy: false,
	hostingChoice: null,
	setEnabled: vi.fn(async () => true),
	...overrides,
});

const makeAccount = (claimed: boolean | null): PlayitAccount => ({
	claimed,
	claimState: { status: 'idle', claimUrl: null, error: null },
	busy: false,
	connectAccount: vi.fn(async () => {}),
	disconnectAccount: vi.fn(async () => {}),
});

const server = { directory: 'C:/servers/Survival', status: 'offline' } as Server;

const renderPage = (tunnel: ServerTunnel, account: PlayitAccount) => {
	tunnelState.current = tunnel;
	accountState.current = account;
	return render(
		<MemoryRouter>
			<NetworkSettingsSection server={server} />
		</MemoryRouter>,
	);
};

describe('NetworkSettingsSection', () => {
	it('shows the tunnel and router forwarding as two subsections of one page', () => {
		renderPage(makeTunnel(), makeAccount(true));
		expect(screen.getByRole('heading', { level: 3, name: 'Tunnel' })).toBeInTheDocument();
		expect(screen.getByRole('heading', { level: 3, name: 'Router forwarding' })).toBeInTheDocument();
		expect(screen.getByRole('checkbox', { name: 'Public tunneling' })).toBeInTheDocument();
		expect(screen.getByRole('checkbox', { name: /Forward the port automatically/ })).toBeInTheDocument();
	});

	it('puts the finish-setup prompt above both subsections when a tunnel was picked without an account', () => {
		renderPage(makeTunnel({ hostingChoice: 'tunnel' }), makeAccount(false));
		const prompt = screen.getByText('Link playit.gg to finish tunnel setup');
		const tunnelHeading = screen.getByRole('heading', { level: 3, name: 'Tunnel' });
		expect(prompt.compareDocumentPosition(tunnelHeading) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
		// The prompt replaces the generic "connect an account" card.
		expect(screen.queryByText('Connect a playit.gg account')).not.toBeInTheDocument();
	});

	it('shows no prompt without a pending tunnel choice', () => {
		renderPage(makeTunnel(), makeAccount(false));
		expect(screen.queryByText('Link playit.gg to finish tunnel setup')).not.toBeInTheDocument();
		expect(screen.getByText('Connect a playit.gg account')).toBeInTheDocument();
	});
});
