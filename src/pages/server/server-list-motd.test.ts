import { describe, expect, it } from 'vitest';

import type { ProviderName } from '@/lib/mserve-schema';
import { invokeMock, mockInvoke } from '@/test/tauri-mock';

import { resolveServerListMotdSource, VELOCITY_DEFAULT_MOTD } from './server-list-motd';

describe('resolveServerListMotdSource', () => {
	it.each<[ProviderName, string, string]>([
		['paper', 'server.properties', 'legacy'],
		['vanilla', 'server.properties', 'legacy'],
		['fabric', 'server.properties', 'legacy'],
		['velocity', 'velocity.toml', 'minimessage'],
		['bungeecord', 'config.yml', 'legacy'],
	])('picks the file and format for %s', (provider, fileName, format) => {
		const source = resolveServerListMotdSource(provider);
		expect(source?.fileName).toBe(fileName);
		expect(source?.format).toBe(format);
	});

	it('only lets server.properties be created before the first start', () => {
		expect(resolveServerListMotdSource('paper')?.creatableBeforeFirstStart).toBe(true);
		expect(resolveServerListMotdSource('velocity')?.creatableBeforeFirstStart).toBe(false);
		expect(resolveServerListMotdSource('bungeecord')?.creatableBeforeFirstStart).toBe(false);
	});
});

describe('the Velocity source', () => {
	const velocity = () => {
		const source = resolveServerListMotdSource('velocity');
		if (!source) throw new Error('no velocity source');
		return source;
	};
	const mockFile = (content: string) => {
		mockInvoke('scan_managed_server_config_files', () => [{ fileName: 'velocity.toml', exists: true }]);
		mockInvoke('read_managed_server_config_file', () => ({ fileName: 'velocity.toml', content }));
	};

	it("shows Velocity's default when velocity.toml has no motd, and adds the key on save", async () => {
		const content = '# comment\nbind = "0.0.0.0:25565"\n\n[servers]\nlobby = "127.0.0.1:30066"\n';
		mockFile(content);
		mockInvoke('write_managed_server_config_file', (args) => ({
			fileName: 'velocity.toml',
			content: (args as { payload: { content: string } }).payload.content,
		}));

		const loaded = await velocity().load('C:/proxy');
		expect(loaded.value).toBe(VELOCITY_DEFAULT_MOTD);

		const saved = await velocity().save('C:/proxy', loaded, '<gold>One\n<gray>Two');
		const written = (invokeMock.mock.calls.find(([command]) => command === 'write_managed_server_config_file')?.[1] ??
			{}) as { payload: { content: string; loadedContent: string } };
		expect(written.payload.content).toBe(
			'# comment\nbind = "0.0.0.0:25565"\nmotd = "<gold>One\\n<gray>Two"\n\n[servers]\nlobby = "127.0.0.1:30066"\n',
		);
		expect(written.payload.loadedContent).toBe(content);
		// The next save patches what was just written.
		expect(saved.content).toBe(written.payload.content);
		expect(saved.value).toBe('<gold>One\n<gray>Two');
	});
});
