import { describe, expect, it } from 'vitest';
import {
	getManagedServerConfigFileDefinitions,
	isConfigFileVisibleAtLevel,
	resolveConfigFileSectionId,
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

describe('resolveConfigFileSectionId', () => {
	it('maps a staged file to the section that edits it', () => {
		expect(resolveConfigFileSectionId('ops.json')).toBe('ops-json');
		expect(resolveConfigFileSectionId('bukkit.yml')).toBe('bukkit-yml');
		expect(resolveConfigFileSectionId('velocity.toml')).toBe('velocity-toml');
		// BungeeCord's config.yml is only edited through the Server list.
		expect(resolveConfigFileSectionId('config.yml')).toBe('server-list');
		expect(resolveConfigFileSectionId('paper.yml')).toBeNull();
	});
});
