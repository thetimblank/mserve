import { describe, expect, it } from 'vitest';
import {
	CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING,
	getManagedServerConfigFileDefinitions,
	isConfigFileVisibleAtLevel,
} from './server-config-files';

const visibleKinds = (level: 'beginner' | 'standard' | 'advanced', providerKind: 'plugin' | 'proxy') =>
	getManagedServerConfigFileDefinitions(providerKind, providerKind === 'proxy' ? 'velocity' : 'paper')
		.filter((definition) => isConfigFileVisibleAtLevel(definition, level))
		.map((definition) => definition.kind);

describe('isConfigFileVisibleAtLevel', () => {
	it('gives beginners only the main config file', () => {
		expect(visibleKinds('beginner', 'plugin')).toEqual(['server-properties']);
		expect(visibleKinds('beginner', 'proxy')).toEqual(['velocity-toml']);
	});

	it('adds the non-YAML files at standard', () => {
		const kinds = visibleKinds('standard', 'plugin');
		expect(kinds).toContain('server-properties');
		expect(kinds).toContain('whitelist-json');
		expect(kinds).not.toContain('bukkit-yml');
		expect(visibleKinds('standard', 'proxy')).toContain('velocity-toml');
	});

	it('adds the YAML editors at advanced', () => {
		expect(visibleKinds('advanced', 'plugin')).toContain('bukkit-yml');
	});
});

describe('CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING', () => {
	it('locks the ops and ban lists, which a running server writes back over a saved edit (BUG-009)', () => {
		expect(CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING).toEqual(
			expect.arrayContaining(['ops-json', 'banned-ips-json', 'banned-players-json']),
		);
	});

	it('keeps the whitelist editable, since saving it makes the running server reload it', () => {
		expect(CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING).not.toContain('whitelist-json');
	});

	it('keeps server.properties editable, since a save while running is staged for the next start', () => {
		expect(CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING).not.toContain('server-properties');
	});

	it('locks every other file, since the backend refuses to save it while the server runs (BUG-042)', () => {
		const definitions = [
			...getManagedServerConfigFileDefinitions('plugin', 'paper'),
			...getManagedServerConfigFileDefinitions('proxy', 'velocity'),
		];
		const editable = definitions
			.map((definition) => definition.kind)
			.filter((kind) => !CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING.includes(kind));
		expect(editable.sort()).toEqual(['server-properties', 'whitelist-json']);
	});
});
