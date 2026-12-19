import { beforeEach, describe, expect, it, vi } from 'vitest';
import { toast } from 'sonner';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';
import { applyHostingChoice } from './apply-hosting-choice';

vi.mock('sonner', () => ({ toast: { error: vi.fn() } }));

const directory = 'C:/servers/Test';
const commands = () => invokeMock.mock.calls.map(([cmd]) => cmd);

describe('applyHostingChoice', () => {
	beforeEach(() => {
		vi.mocked(toast.error).mockClear();
	});

	it('turns on UPnP for port forwarding when the checkbox is on', async () => {
		await applyHostingChoice({ directory, choice: 'port-forward', upnpAutoForward: true });
		expect(invokeMock).toHaveBeenCalledWith('set_server_upnp', { directory, enabled: true });
		expect(commands()).not.toContain('set_server_tunnel');
	});

	it('leaves UPnP off for a manual port forward', async () => {
		await applyHostingChoice({ directory, choice: 'port-forward', upnpAutoForward: false });
		expect(commands()).toEqual([]);
	});

	it('turns the tunnel on only when a playit.gg account is linked', async () => {
		mockInvoke('get_playit_status', () => ({ claimed: true }));
		await applyHostingChoice({ directory, choice: 'tunnel', upnpAutoForward: true });
		expect(invokeMock).toHaveBeenCalledWith('set_server_tunnel', { directory, enabled: true });
		expect(commands()).not.toContain('set_server_upnp');
	});

	it('skips the tunnel without a linked account (the server page prompts instead)', async () => {
		mockInvoke('get_playit_status', () => ({ claimed: false }));
		await applyHostingChoice({ directory, choice: 'tunnel', upnpAutoForward: true });
		expect(commands()).toEqual(['get_playit_status']);
	});

	it('does nothing for local only or no choice', async () => {
		await applyHostingChoice({ directory, choice: 'local', upnpAutoForward: true });
		await applyHostingChoice({ directory, choice: null, upnpAutoForward: true });
		expect(commands()).toEqual([]);
	});

	it('turns a failure into a toast instead of throwing', async () => {
		mockInvoke('set_server_upnp', () => {
			throw 'Server directory does not exist.';
		});
		await expect(
			applyHostingChoice({ directory, choice: 'port-forward', upnpAutoForward: true }),
		).resolves.toBeUndefined();
		expect(toast.error).toHaveBeenCalledWith(
			"Server created, but UPnP router forwarding couldn't be turned on: Server directory does not exist. Try again in the server's settings.",
		);

		mockInvoke('get_playit_status', () => ({ claimed: true }));
		mockInvoke('set_server_tunnel', () => {
			throw 'playit.gg is down.';
		});
		await expect(applyHostingChoice({ directory, choice: 'tunnel', upnpAutoForward: true })).resolves.toBeUndefined();
		expect(toast.error).toHaveBeenCalledTimes(2);
	});
});
