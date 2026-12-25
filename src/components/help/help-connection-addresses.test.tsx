import { render, screen } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import { afterEach, describe, expect, it, vi } from 'vitest';
import { TooltipProvider } from '@/components/ui/tooltip';
import { setPublicIpLookupEnabled } from '@/hooks/use-ip-address';
import { ConnectionAddresses } from './help-connection-addresses';

vi.mock('@tauri-apps/api/core', () => ({ invoke: vi.fn(async () => '203.0.113.7') }));

const renderAddresses = () =>
	render(
		<TooltipProvider>
			<ConnectionAddresses />
		</TooltipProvider>,
	);

const commands = () => vi.mocked(invoke).mock.calls.map(([command]) => command);

afterEach(() => {
	localStorage.clear();
	vi.mocked(invoke).mockClear();
});

describe('public IP lookup switch', () => {
	it('never asks for the public IP while off, and says why it is missing', async () => {
		setPublicIpLookupEnabled(false);
		renderAddresses();

		expect(await screen.findByText('Turned off in Settings')).toBeInTheDocument();
		expect(commands()).toEqual(['get_local_ip']);
	});

	it('hides an address found earlier in the session once turned off', async () => {
		const first = renderAddresses();
		expect(await screen.findAllByText('XXX.XXX.X.X')).toHaveLength(2);
		expect(commands()).toContain('get_public_ip');
		first.unmount();

		setPublicIpLookupEnabled(false);
		renderAddresses();
		expect(await screen.findByText('Turned off in Settings')).toBeInTheDocument();
	});
});
