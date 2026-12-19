import { describe, expect, it, vi } from 'vitest';
import { render, screen, waitFor } from '@testing-library/react';
import type { PlayitAccount } from '@/hooks/use-playit-account';
import type { ServerTunnel } from './hooks/use-server-tunnel';
import { TunnelSetupPrompt } from './tunnel-setup-prompt';

vi.mock('@tauri-apps/plugin-opener', () => ({ openUrl: vi.fn() }));

const makeTunnel = (overrides: Partial<ServerTunnel> = {}): ServerTunnel => ({
	enabled: false,
	status: 'disabled',
	address: null,
	error: null,
	message: null,
	busy: false,
	hostingChoice: 'tunnel',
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

const PROMPT = 'Link playit.gg to finish tunnel setup';

describe('TunnelSetupPrompt', () => {
	it('asks to link playit.gg while a picked tunnel has no account', () => {
		const account = makeAccount(false);
		render(<TunnelSetupPrompt tunnel={makeTunnel()} account={account} />);
		expect(screen.getByText(PROMPT)).toBeInTheDocument();
		screen.getByRole('button', { name: /link playit\.gg/i }).click();
		expect(account.connectAccount).toHaveBeenCalledTimes(1);
	});

	it('stays hidden for servers without a tunnel choice or with the tunnel on', () => {
		const { rerender, container } = render(
			<TunnelSetupPrompt tunnel={makeTunnel({ hostingChoice: null })} account={makeAccount(false)} />,
		);
		expect(container).toBeEmptyDOMElement();
		rerender(<TunnelSetupPrompt tunnel={makeTunnel({ hostingChoice: 'local' })} account={makeAccount(false)} />);
		expect(container).toBeEmptyDOMElement();
		rerender(<TunnelSetupPrompt tunnel={makeTunnel({ enabled: true })} account={makeAccount(false)} />);
		expect(container).toBeEmptyDOMElement();
	});

	it('turns the tunnel on once the account is linked', async () => {
		const tunnel = makeTunnel();
		render(<TunnelSetupPrompt tunnel={tunnel} account={makeAccount(true)} />);
		await waitFor(() => expect(tunnel.setEnabled).toHaveBeenCalledWith(true));
		expect(tunnel.setEnabled).toHaveBeenCalledTimes(1);
		expect(screen.queryByText(PROMPT)).toBeNull();
	});

	it('offers a retry when turning the tunnel on fails', async () => {
		const tunnel = makeTunnel({ setEnabled: vi.fn(async () => false) });
		render(<TunnelSetupPrompt tunnel={tunnel} account={makeAccount(true)} />);
		expect(await screen.findByRole('button', { name: /turn on tunnel/i })).toBeInTheDocument();
		expect(tunnel.setEnabled).toHaveBeenCalledTimes(1);
	});
});
