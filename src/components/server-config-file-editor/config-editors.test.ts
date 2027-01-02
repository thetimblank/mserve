import * as TOML from '@iarna/toml';
import { describe, expect, it } from 'vitest';
import { getManagedServerConfigFileDefinitions, type ManagedServerConfigFileDefinition } from '@/lib/server-config-files';
import {
	applyResolvedProfiles,
	buildNewJsonRowValues,
	findRowsNeedingProfiles,
	formatMinecraftDate,
	createJsonRows,
	inferJsonColumns,
	jsonColumnDefaultValue,
	jsonRowsToRecords,
	parseOpPermissionLevel,
	validateJsonRecords,
} from './json-config';
import { parsePropertiesMap } from './properties-config';
import { validatePlainTextContent } from './text-validation';
import { createVelocityTomlContent, parseVelocityEditorState } from './toml-config';

describe('parsePropertiesMap', () => {
	it('reads lines the way Java Properties does instead of rejecting them', () => {
		const values = parsePropertiesMap(
			['#Minecraft server properties', 'motd=A: Minecraft Server', 'level-seed', 'pvp true', 'key = value'].join(
				'\n',
			),
		);

		expect(values.get('motd')).toBe('A: Minecraft Server');
		expect(values.get('level-seed')).toBe('');
		expect(values.get('pvp')).toBe('true');
		expect(values.get('key')).toBe('value');
	});

	it('joins a value continued with a trailing backslash', () => {
		const values = parsePropertiesMap(['motd=Line one \\', '   and two', 'pvp=true'].join('\n'));

		expect(values.get('motd')).toBe('Line one and two');
		expect(values.has('and')).toBe(false);
		expect(values.get('pvp')).toBe('true');
	});
});

describe('JSON list files', () => {
	it('gives new ops the server default level instead of 0', () => {
		const level = inferJsonColumns([], 'ops.json').find((column) => column.key === 'level');
		expect(level && jsonColumnDefaultValue(level)).toBe('4');
	});

	it('rejects whitelist rows the server would drop for a missing UUID', () => {
		expect(() => validateJsonRecords('whitelist.json', [{ uuid: '', name: 'Steve' }])).toThrow(/Row 1/);
		expect(() =>
			validateJsonRecords('whitelist.json', [{ uuid: '069a79f4-44e9-4726-a5be-fca90e38aaf5', name: 'Notch' }]),
		).not.toThrow();
		expect(() => validateJsonRecords('banned-ips.json', [{ ip: '1.2.3.4' }])).not.toThrow();
		// Rows the user didn't touch aren't checked.
		expect(() => validateJsonRecords('whitelist.json', [{ name: 'Steve' }], () => false)).not.toThrow();
	});
});

describe('JSON number cells', () => {
	const columns = inferJsonColumns([], 'ops.json');
	const rowsOf = (...records: Record<string, unknown>[]) => createJsonRows(records, columns);

	it('refuses to save a cleared op level instead of writing 0 (BUG-078)', () => {
		const [notch, unnamed] = rowsOf({ name: 'Notch', level: 4 }, { name: '', level: 2 });
		const cleared = (row: typeof notch) => ({ ...row, values: { ...row.values, level: '' } });

		expect(() => jsonRowsToRecords([cleared(notch)], columns)).toThrow('Level for Notch must be a number.');
		expect(() => jsonRowsToRecords([notch, cleared(unnamed)], columns)).toThrow(
			'Level for row 2 must be a number.',
		);
		expect(jsonRowsToRecords([{ ...notch, values: { ...notch.values, level: '0' } }], columns)[0].level).toBe(0);
	});

	it('still saves an entry that had no level in the file (BUG-078)', () => {
		const rows = rowsOf({ name: 'Notch' }, { name: 'jeb_', level: null });

		expect(() => jsonRowsToRecords(rows, columns)).not.toThrow();
	});
});

describe('op levels', () => {
	const ops = (level: unknown, name = 'Notch') => [
		{ uuid: '069a79f4-44e9-4726-a5be-fca90e38aaf5', name, level },
	];

	it.each([9, 5, -1, 1.5, '9', ''])('refuses the op level %j (BUG-133)', (level) => {
		expect(() => validateJsonRecords('ops.json', ops(level))).toThrow(
			'Level for Notch must be a whole number from 0 to 4.',
		);
	});

	it('names the row of an op without a name (BUG-133)', () => {
		expect(() => validateJsonRecords('ops.json', ops(9, ''), () => true, () => 3)).toThrow(
			'Level for row 3 must be a whole number from 0 to 4.',
		);
	});

	it.each([0, 4, '2'])('accepts the op level %j', (level) => {
		expect(() => validateJsonRecords('ops.json', ops(level))).not.toThrow();
	});

	it('leaves the numbers of other files alone', () => {
		expect(() => validateJsonRecords('whitelist.json', ops(9))).not.toThrow();
	});
});

describe('JSON player lists: add by name', () => {
	const NOTCH = '069a79f4-44e9-4726-a5be-fca90e38aaf5';

	it('reads op-permission-level, defaulting to 4', () => {
		expect(parseOpPermissionLevel('op-permission-level=2\n')).toBe(2);
		expect(parseOpPermissionLevel('op-permission-level=\n')).toBe(4);
		expect(parseOpPermissionLevel('op-permission-level=9\n')).toBe(4);
		expect(parseOpPermissionLevel(null)).toBe(4);
	});

	it('fills ops and ban defaults for a new row', () => {
		const ops = buildNewJsonRowValues('ops.json', inferJsonColumns([], 'ops.json'), { opPermissionLevel: 3 });
		expect(ops).toMatchObject({ uuid: '', name: '', level: '3', bypassesPlayerLimit: 'false' });

		const now = new Date(2026, 11, 18, 9, 5, 7);
		const ban = buildNewJsonRowValues('banned-players.json', inferJsonColumns([], 'banned-players.json'), { now });
		expect(ban).toMatchObject({
			created: formatMinecraftDate(now),
			source: 'mserve',
			expires: 'forever',
			reason: 'Banned by an operator.',
		});
		expect(formatMinecraftDate(now)).toMatch(/^2026-12-18 09:05:07 [+-]\d{4}$/);
	});

	it('looks up new rows without a UUID and renamed rows, not untouched or hand-filled ones', () => {
		const original = new Map([
			['kept', { uuid: NOTCH, name: 'Notch' }],
			['renamed', { uuid: NOTCH, name: 'Notch' }],
		]);
		const rows = [
			{ id: 'kept', values: { uuid: NOTCH, name: 'Notch' } },
			{ id: 'renamed', values: { uuid: NOTCH, name: 'jeb_' } },
			{ id: 'new', values: { uuid: '', name: ' Steve ' } },
			{ id: 'typed', values: { uuid: NOTCH, name: 'Alex' } },
			{ id: 'blank', values: { uuid: '', name: '' } },
		];
		const { requests, missingName } = findRowsNeedingProfiles('whitelist.json', rows, original);
		expect(requests).toEqual([
			{ rowId: 'renamed', name: 'jeb_' },
			{ rowId: 'new', name: 'Steve' },
		]);
		expect(missingName).toEqual(['blank']);
		expect(findRowsNeedingProfiles('banned-ips.json', rows, original).requests).toEqual([]);
	});

	it('applies found profiles and reports the rest per row', () => {
		const rows = [
			{ id: 'a', values: { uuid: '', name: 'notch' } },
			{ id: 'b', values: { uuid: '', name: 'ghost' } },
		];
		const { rows: next, errors } = applyResolvedProfiles(
			rows,
			[
				{ rowId: 'a', name: 'notch' },
				{ rowId: 'b', name: 'ghost' },
			],
			[
				{ query: 'notch', status: 'found', name: 'Notch', uuid: NOTCH, source: 'usercache', error: null },
				{ query: 'ghost', status: 'lookup-failed', name: null, uuid: null, source: null, error: 'Offline.' },
			],
		);
		expect(next[0].values).toEqual({ uuid: NOTCH, name: 'Notch' });
		expect(next[1]).toBe(rows[1]);
		expect(errors).toEqual({ b: 'Offline.' });
	});
});

describe('validatePlainTextContent', () => {
	it('accepts valid YAML (including an all-comment file) and rejects broken YAML', () => {
		expect(() => validatePlainTextContent('# only comments\n', 'yaml')).not.toThrow();
		expect(() => validatePlainTextContent('settings:\n  a: [1, 2\n', 'yaml')).toThrow();
	});
});

describe('createVelocityTomlContent', () => {
	const definition = getManagedServerConfigFileDefinitions('proxy', 'velocity').find(
		(entry) => entry.kind === 'velocity-toml',
	)!;
	const content = `# Velocity config
bind = "0.0.0.0:25565"
motd = "<#09add3>A Velocity Server"
online-mode = true

[servers]
# Backends
lobby = "127.0.0.1:30066"
factions = "127.0.0.1:30067"
try = ["lobby"]
`;

	it('drops a backend that was deleted from the servers field, and keeps comments', () => {
		const state = parseVelocityEditorState(content, definition);
		const servers = JSON.parse(state.values.servers) as Record<string, string>;
		delete servers.factions;

		const featuredKeySet = new Set(definition.featuredProperties.map((property) => property.key));
		const next = createVelocityTomlContent({
			content,
			root: state.root,
			values: { ...state.values, servers: JSON.stringify(servers) },
			advancedKeys: Object.keys(state.root).filter((key) => key !== 'servers' && !featuredKeySet.has(key)),
			featuredKeySet,
			definition,
		});

		expect(TOML.parse(next).servers).toEqual({ lobby: '127.0.0.1:30066', try: ['lobby'] });
		expect(next).toContain('# Velocity config');
		expect(next).toContain('# Backends');
	});

	const featuredKeySet = new Set(definition.featuredProperties.map((property) => property.key));
	const save = (
		source: string,
		edits: Record<string, string> = {},
		saveDefinition: ManagedServerConfigFileDefinition = definition,
	) => {
		const keys = new Set(saveDefinition.featuredProperties.map((property) => property.key));
		const state = parseVelocityEditorState(source, saveDefinition);
		return createVelocityTomlContent({
			content: source,
			root: state.root,
			values: { ...state.values, ...edits },
			advancedKeys: Object.keys(state.root).filter((key) => key !== 'servers' && !keys.has(key)),
			featuredKeySet: keys,
			definition: saveDefinition,
		});
	};

	it('saves a file missing featured keys without writing 0 or false for them (BUG-032)', () => {
		expect(featuredKeySet.has('show-max-players')).toBe(true);
		const next = TOML.parse(save(content));

		expect(next).not.toHaveProperty('show-max-players');
		expect(next).not.toHaveProperty('log-player-connections');
		expect(next).not.toHaveProperty('log-command-executions');
		expect(next.bind).toBe('0.0.0.0:25565');
		expect(next['online-mode']).toBe(true);
	});

	it('adds nothing to a minimal file saved with no edits (BUG-032)', () => {
		const minimal = 'bind = "0.0.0.0:25565"\n';
		expect(save(minimal)).toBe(minimal);
	});

	it('still writes a missing featured key the user set explicitly (BUG-032)', () => {
		const next = TOML.parse(
			save(content, { 'show-max-players': '50', 'log-player-connections': 'false' }),
		);

		expect(next['show-max-players']).toBe(50);
		expect(next.advanced).toEqual({ 'log-player-connections': false });
	});

	it('shows a missing online-mode as on and writes it only when turned off (BUG-034)', () => {
		const minimal = 'bind = "0.0.0.0:25565"\n';

		expect(parseVelocityEditorState(minimal, definition).values['online-mode']).toBe('true');
		expect(save(minimal, { 'online-mode': 'true' })).toBe(minimal);
		expect(TOML.parse(save(minimal, { 'online-mode': 'false' }))['online-mode']).toBe(false);
	});

	it('refuses to save a cleared number that had a value (BUG-062)', () => {
		const withNumbers = `show-max-players = 500\nconfig-limit = 7\n${content}`;

		expect(() => save(withNumbers, { 'show-max-players': '' })).toThrow(
			'Show max players must be a whole number.',
		);
		// A non-featured number, from the Advanced properties section.
		expect(() => save(withNumbers, { 'config-limit': '' })).toThrow('Config Limit must be a valid number.');
		expect(save(withNumbers, { 'show-max-players': '0' })).toContain('show-max-players = 0');
	});

	it('edits the MOTD as plain stored text, MiniMessage tags and line breaks as written', () => {
		const twoLines = content.replace('"<#09add3>A Velocity Server"', '"<red>One\\n  <bold>Two"');

		expect(parseVelocityEditorState(twoLines, definition).values.motd).toBe('<red>One\n  <bold>Two');
		expect(save(twoLines)).toBe(twoLines);
		const edited = save(twoLines, { motd: '<gold>New\n<gray>Line' });
		expect(edited).toBe(twoLines.replace('"<red>One\\n  <bold>Two"', '"<gold>New\\n<gray>Line"'));
	});

	it('keeps a featured value that was already blank in the file (BUG-062)', () => {
		const blank = 'show-max-players = ""\nonline-mode = ""\nbind = "0.0.0.0:25565"\n';

		expect(save(blank)).toBe(blank);
		expect(save(blank, { bind: '0.0.0.0:25577' })).toBe(blank.replace('25565', '25577'));
	});

	it('refuses to save a cleared bind (BUG-080)', () => {
		for (const cleared of ['', '   ']) {
			expect(() => save(content, { bind: cleared })).toThrow(
				'Bind must be an address and port, like 0.0.0.0:25565.',
			);
		}
	});

	it('does not ask for a bind the file never had, or had blank (BUG-080)', () => {
		const missing = 'show-max-players = 500\n';
		expect(save(missing, { bind: '' })).toBe(missing);
		expect(save(missing, { bind: '', 'show-max-players': '20' })).toBe('show-max-players = 20\n');

		for (const blank of ['', '  ']) {
			const source = `bind = "${blank}"\nshow-max-players = 500\n`;
			expect(save(source, { 'show-max-players': '20' })).toBe(source.replace('500', '20'));
		}
	});

	it('appends a missing table and keeps the rest of the file as written (BUG-089)', () => {
		const next = save(content, { 'log-command-executions': 'true' });

		expect(next).toBe(`${content}\n[advanced]\nlog-command-executions = true\n`);
	});

	// The featured keys and their tables in Velocity's generated velocity.toml (config-version 2.8).
	const generated = `bind = "0.0.0.0:25565"
motd = "<#09add3>A Velocity Server"
show-max-players = 500
online-mode = true

[servers]
lobby = "127.0.0.1:30066"
try = ["lobby"]

[advanced]
compression-threshold = 256
# Enables the logging of commands
log-command-executions = false
log-player-connections = true
accepts-transfers = false
`;

	it("shows Velocity's own generated defaults for missing keys (BUG-061)", () => {
		const defaults = parseVelocityEditorState('', definition).values;
		const shown = parseVelocityEditorState(generated, definition).values;

		expect(shown['log-player-connections']).toBe('true');
		for (const { key } of definition.featuredProperties) {
			// The generated backends are only examples.
			if (key === 'servers' || key === 'try') continue;
			expect(defaults[key], key).toBe(shown[key]);
		}
	});

	it('reads and writes the logging settings in [advanced] (BUG-061)', () => {
		expect(save(generated)).toBe(generated);
		expect(save(generated, { 'log-command-executions': 'true', 'log-player-connections': 'false' })).toBe(
			generated
				.replace('log-command-executions = false', 'log-command-executions = true')
				.replace('log-player-connections = true', 'log-player-connections = false'),
		);
	});

	it('keeps the logging settings out of the advanced table field, so neither overwrites the other (BUG-061)', () => {
		const advanced = JSON.parse(parseVelocityEditorState(generated, definition).values.advanced);
		expect(advanced).toEqual({ 'compression-threshold': 256, 'accepts-transfers': false });

		const edits = {
			advanced: JSON.stringify({ ...advanced, 'compression-threshold': 512 }),
			'log-command-executions': 'true',
		};
		expect(save(generated, edits)).toBe(
			generated
				.replace('threshold = 256', 'threshold = 512')
				.replace('log-command-executions = false', 'log-command-executions = true'),
		);

		const blank = generated.replace('log-player-connections = true', 'log-player-connections = ""');
		expect(save(blank)).toBe(blank);
	});

	it('ignores a stray top-level logging key, as Velocity does (BUG-061)', () => {
		const stray = `log-command-executions = true\n${generated}`;

		expect(parseVelocityEditorState(stray, definition).values['log-command-executions']).toBe('false');
		expect(save(stray)).toBe(stray);
	});

	it('does not refuse to save when a featured enum key is missing (BUG-032)', () => {
		const withEnum: ManagedServerConfigFileDefinition = {
			...definition,
			featuredProperties: [
				...definition.featuredProperties,
				{
					key: 'player-info-forwarding-mode',
					label: 'Forwarding mode',
					description: 'How player info reaches the backends.',
					type: 'enum',
					options: [
						{ value: 'none', label: 'None' },
						{ value: 'modern', label: 'Modern' },
					],
				},
			],
		};

		const next = TOML.parse(save(content, {}, withEnum));
		expect(next).not.toHaveProperty('player-info-forwarding-mode');
		expect(TOML.parse(save(content, { 'player-info-forwarding-mode': 'modern' }, withEnum))).toHaveProperty(
			'player-info-forwarding-mode',
			'modern',
		);
	});
});
