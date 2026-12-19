import { describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen, waitFor } from '@testing-library/react';

import type { Server } from '@/data/servers';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import { WhitelistJoinPromptSetting } from './whitelist-join-prompt-setting';

vi.mock('sonner', () => ({ toast: { error: vi.fn(), info: vi.fn(), success: vi.fn() } }));

const updateServer = vi.fn();
vi.mock('@/data/servers', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/servers')>()),
	useServers: () => ({ updateServer }),
}));

// jsdom has no scrollIntoView, which Radix Select calls on the selected option.
Element.prototype.scrollIntoView ??= () => {};

const server = { id: 'srv', directory: 'C:/servers/Survival', status: 'online' } as Server;

const choose = async (label: string) => {
	const trigger = screen.getByRole('combobox', { name: 'Join prompt' });
	fireEvent.keyDown(trigger, { key: 'Enter' });
	fireEvent.click(await screen.findByRole('option', { name: label }));
};

describe('WhitelistJoinPromptSetting', () => {
	it('reads an unset value as until handled', () => {
		render(<WhitelistJoinPromptSetting server={server} />);
		expect(screen.getByRole('combobox', { name: 'Join prompt' })).toHaveTextContent('Until handled');
	});

	it('saves a change at once through its own command, while the server runs, and applies it live', async () => {
		mockInvoke('set_server_whitelist_join_prompt', () => undefined);
		render(<WhitelistJoinPromptSetting server={server} />);

		await choose('Auto-hide after 1 min');

		await waitFor(() =>
			expect(invokeMock).toHaveBeenCalledWith('set_server_whitelist_join_prompt', {
				directory: server.directory,
				mode: 'auto-hide',
			}),
		);
		expect(updateServer).toHaveBeenCalledWith('srv', { whitelist_join_prompt: 'auto-hide' });
		// Never the staged settings path.
		expect(invokeMock.mock.calls.map(([command]) => command)).not.toContain('update_server_settings');
	});
});
