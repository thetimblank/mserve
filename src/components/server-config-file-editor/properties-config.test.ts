// Characterization tests for properties-config.ts: they pin what the
// server.properties editor does today (parse, serialize, save), so a later
// change can't silently alter it.
import { describe, expect, it } from 'vitest';
import {
	getManagedServerConfigFileDefinitions,
	type ManagedServerConfigFileDefinition,
} from '@/lib/server-config-files';
import {
	createServerPropertiesContent,
	isMserveManagedPropertyKey,
	parsePropertiesMap,
	parseServerPropertiesEditorState,
	serializePropertiesMap,
} from './properties-config';
import { parsePropertyNumber } from './utils';

const serverProperties = (): ManagedServerConfigFileDefinition => {
	const definition = getManagedServerConfigFileDefinitions('plugin', 'paper').find(
		(entry) => entry.kind === 'server-properties',
	);
	if (!definition) throw new Error('server.properties definition missing');
	return definition;
};

const featuredKeys = () => serverProperties().featuredProperties.map((property) => property.key);

/** A server.properties as a 1.14+ server writes it (all featured keys present). */
const FULL_FILE = [
	'#Minecraft server properties',
	'#Fri Dec 11 10:00:00 EST 2026',
	'allow-flight=false',
	'difficulty=easy',
	'gamemode=survival',
	'level-name=world',
	'max-players=20',
	'motd=A Minecraft Server',
	'online-mode=true',
	'server-ip=',
	'server-port=25565',
	'spawn-protection=16',
	'view-distance=10',
	'white-list=false',
].join('\n');

/** Parse + save with no edits, the way the editor round-trips a file. */
const saveUnchanged = (content: string) => {
	const { sourceValues, values } = parseServerPropertiesEditorState(
		content,
		serverProperties().featuredProperties,
	);
	return createServerPropertiesContent(sourceValues, values, serverProperties());
};

const linesOf = (content: string) => content.split('\n');

describe('parsePropertiesMap (characterization)', () => {
	it('returns an empty map for empty or comment-only content', () => {
		expect(parsePropertiesMap('').size).toBe(0);
		expect(parsePropertiesMap('# a\n! b\n\n   \n').size).toBe(0);
	});

	it('accepts =, : and whitespace separators and trims leading indentation', () => {
		const values = parsePropertiesMap(['a=1', 'b:2', 'c 3', '   d = 4', '\te\t5'].join('\n'));
		expect(Object.fromEntries(values)).toEqual({ a: '1', b: '2', c: '3', d: '4', e: '5' });
	});

	it('handles CRLF line endings', () => {
		const values = parsePropertiesMap('a=1\r\nb=2\r\n');
		expect(values.get('a')).toBe('1');
		expect(values.get('b')).toBe('2');
	});

	it('keeps the last value when a key repeats', () => {
		expect(parsePropertiesMap('pvp=true\npvp=false').get('pvp')).toBe('false');
	});

	it('trims trailing whitespace from values (Java keeps it)', () => {
		expect(parsePropertiesMap('motd=hi   ').get('motd')).toBe('hi');
	});

	it('keeps only the first separator, so later = and : stay in the value', () => {
		expect(parsePropertiesMap('motd=a=b:c').get('motd')).toBe('a=b:c');
	});

	it('leaves escapes undecoded in keys and values', () => {
		const values = parsePropertiesMap(['a\\=b=c', 'motd=\\u00A7aHi'].join('\n'));
		expect(values.get('a\\=b')).toBe('c');
		expect(values.get('motd')).toBe('\\u00A7aHi');
	});

	it('does not continue a line that ends in an even number of backslashes', () => {
		const values = parsePropertiesMap(['path=C:\\\\', 'next=1'].join('\n'));
		expect(values.get('path')).toBe('C:\\\\');
		expect(values.get('next')).toBe('1');
	});

	it('drops a trailing continuation backslash on the last line, as Java does', () => {
		expect(parsePropertiesMap('motd=end\\').get('motd')).toBe('end');
	});

	it('throws on a line with no key', () => {
		expect(() => parsePropertiesMap('=value')).toThrow('Invalid properties line: =value');
		expect(() => parsePropertiesMap(':value')).toThrow(/Invalid properties line/);
	});
});

describe('serializePropertiesMap (characterization)', () => {
	it('writes featured keys first in their order, then the rest sorted, with a trailing newline', () => {
		const values = new Map([
			['zeta', '1'],
			['motd', 'Hi'],
			['alpha', '2'],
			['max-players', '20'],
		]);
		expect(serializePropertiesMap(values, ['max-players', 'motd'])).toBe(
			'max-players=20\nmotd=Hi\nalpha=2\nzeta=1\n',
		);
	});

	it('skips featured keys that are not in the map and ignores duplicate featured keys', () => {
		const values = new Map([['b', '1']]);
		expect(serializePropertiesMap(values, ['missing', 'b', 'b'])).toBe('b=1\n');
	});

	it('writes a lone newline for an empty map and drops comments', () => {
		expect(serializePropertiesMap(new Map(), ['motd'])).toBe('\n');
	});
});

describe('values the user did not touch', () => {
	const save = (content: string, patch: Record<string, string>) => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			content,
			serverProperties().featuredProperties,
		);
		return linesOf(createServerPropertiesContent(sourceValues, { ...values, ...patch }, serverProperties()));
	};

	it('keep their trailing spaces when another one is saved (BUG-076)', () => {
		const untouched = ['motd=Hi there  ', 'server-port=25570 ', 'gamemode=0 ', 'online-mode=TRUE ', 'level-name=w \t'];
		const lines = save([...untouched, 'max-players=20'].join('\n'), { 'max-players': '30' });
		expect(lines).toEqual(expect.arrayContaining([...untouched, 'max-players=30']));
	});

	it('show trailing spaces in text fields only (BUG-076)', () => {
		const { values } = parseServerPropertiesEditorState(
			'motd=Hi  \nserver-port= 25570 \ngamemode=0 ',
			serverProperties().featuredProperties,
		);
		expect(values).toEqual({ motd: 'Hi  ', 'server-port': '25570', gamemode: 'survival' });
	});

	it('are never pulled into a value that ends in a backslash', () => {
		expect(save('motd=x\nspawn-protection=16', { motd: 'half typed \\' })).toEqual([
			'motd=half typed \\\\',
			'spawn-protection=16',
			'',
		]);
	});
});

describe('parseServerPropertiesEditorState (characterization)', () => {
	it('shows the MOTD as stored: escapes and codes as written (the preview lives in Server List)', () => {
		const { values, sourceValues } = parseServerPropertiesEditorState(
			'motd=\\u00A7aLine one\\nLine two',
			serverProperties().featuredProperties,
		);
		expect(values.motd).toBe('\\u00A7aLine one\\nLine two');
		expect(sourceValues.get('motd')).toBe('\\u00A7aLine one\\nLine two');
	});

	it('adds no missing featured key, the MOTD included', () => {
		const { values } = parseServerPropertiesEditorState('pvp=true', serverProperties().featuredProperties);
		expect(values).toEqual({ pvp: 'true' });
	});
});

describe('createServerPropertiesContent (characterization)', () => {
	it('round-trips a complete file: featured keys first, the rest sorted, comments dropped', () => {
		const output = saveUnchanged(FULL_FILE);
		expect(linesOf(output)).toEqual([
			'motd=A Minecraft Server',
			'spawn-protection=16',
			'white-list=false',
			'view-distance=10',
			'max-players=20',
			'gamemode=survival',
			'difficulty=easy',
			'server-port=25565',
			'server-ip=',
			'online-mode=true',
			'allow-flight=false',
			'level-name=world',
			'',
		]);
		expect(featuredKeys()).toEqual(linesOf(output).slice(0, 10).map((line) => line.split('=')[0]));
	});

	it('is stable: saving its own output again changes nothing', () => {
		const once = saveUnchanged(FULL_FILE);
		expect(saveUnchanged(once)).toBe(once);
	});

	it('normalizes edited numbers and booleans', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE,
			serverProperties().featuredProperties,
		);
		const output = createServerPropertiesContent(
			sourceValues,
			{
				...values,
				'max-players': ' 050 ',
				'view-distance': '1e1',
				'spawn-protection': '0x10',
				'white-list': 'TRUE',
				'online-mode': 'yes',
			},
			serverProperties(),
		);
		const lines = linesOf(output);
		expect(lines).toContain('max-players=50');
		expect(lines).toContain('view-distance=10');
		expect(lines).toContain('spawn-protection=16');
		expect(lines).toContain('white-list=true');
		// Anything but "true" (case-insensitive) is written as false.
		expect(lines).toContain('online-mode=false');
	});

	it('writes string fields untrimmed and non-featured edits as given', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE,
			serverProperties().featuredProperties,
		);
		const output = createServerPropertiesContent(
			sourceValues,
			{ ...values, 'server-ip': ' 10.0.0.5 ', 'level-name': 'other', 'new-key': 'x' },
			serverProperties(),
		);
		const lines = linesOf(output);
		expect(lines).toContain('server-ip= 10.0.0.5 ');
		expect(lines).toContain('level-name=other');
		expect(lines).toContain('new-key=x');
	});

	it('writes the plain MOTD field back exactly as typed, escapes included', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE,
			serverProperties().featuredProperties,
		);
		const output = createServerPropertiesContent(
			sourceValues,
			{ ...values, motd: '\\u00A7cTop\\nBottom' },
			serverProperties(),
		);
		expect(linesOf(output)[0]).toBe('motd=\\u00A7cTop\\nBottom');
	});

	it('round-trips an escaped MOTD it did not touch byte for byte', () => {
		const file = FULL_FILE.replace('motd=A Minecraft Server', 'motd=\\    \\u00A7lBold\\u00A7r\\nTwo');
		expect(linesOf(saveUnchanged(file))[0]).toBe('motd=\\    \\u00A7lBold\\u00A7r\\nTwo');
	});

	it('rejects bad numbers, ports, negatives and unknown enum values', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE,
			serverProperties().featuredProperties,
		);
		const save = (patch: Record<string, string>) =>
			createServerPropertiesContent(sourceValues, { ...values, ...patch }, serverProperties());

		expect(() => save({ 'max-players': '1.5' })).toThrow('Max players must be a whole number.');
		expect(() => save({ 'max-players': 'abc' })).toThrow('Max players must be a whole number.');
		expect(() => save({ 'max-players': '-1' })).toThrow('Max players must be 0 or greater.');
		expect(() => save({ 'spawn-protection': '-1' })).toThrow('Spawn protection must be 0 or greater.');
		expect(() => save({ 'server-port': '0' })).toThrow('Server port must be between 1 and 65535.');
		expect(() => save({ 'server-port': '65536' })).toThrow('Server port must be between 1 and 65535.');
		expect(() => save({ gamemode: 'hardcore' })).toThrow('Gamemode must be one of the supported options.');
		expect(() => save({ difficulty: 'Easy' })).toThrow('Difficulty must be one of the supported options.');
		expect(save({ 'server-port': '65535' })).toContain('server-port=65535');
		expect(save({ 'server-port': '1' })).toContain('server-port=1');
	});

	it('saves a file with no gamemode without adding one (BUG-001)', () => {
		const withoutGamemode = linesOf(FULL_FILE)
			.filter((line) => !line.startsWith('gamemode='))
			.join('\n');
		const output = saveUnchanged(withoutGamemode);
		expect(output).not.toMatch(/^gamemode=/m);
	});

	it('saves a file with no server-port without adding one (BUG-001)', () => {
		const withoutPort = linesOf(FULL_FILE)
			.filter((line) => !line.startsWith('server-port='))
			.join('\n');
		const output = saveUnchanged(withoutPort);
		expect(output).not.toMatch(/^server-port=/m);
	});

	it('does not invent 0 or false for missing numeric and boolean keys, so online-mode is never turned off (BUG-001)', () => {
		const sparse = ['difficulty=easy', 'gamemode=survival', 'server-port=25565'].join('\n');
		const output = saveUnchanged(sparse);
		for (const key of [
			'max-players',
			'view-distance',
			'spawn-protection',
			'white-list',
			'online-mode',
			'server-ip',
			'motd',
		]) {
			expect(output).not.toMatch(new RegExp(`^${key}=`, 'm'));
		}
	});

	it('saves a whitelist toggle on a fresh motd-only file (BUG-001)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			'motd=My Server\n',
			serverProperties().featuredProperties,
		);
		const output = createServerPropertiesContent(
			sourceValues,
			{ ...values, 'white-list': 'true' },
			serverProperties(),
		);
		expect(output).toBe('motd=My Server\nwhite-list=true\n');
	});

	it('keeps a blank featured value the file already had instead of rewriting it (BUG-001)', () => {
		const blank = FULL_FILE.replace('max-players=20', 'max-players=').replace(
			'online-mode=true',
			'online-mode=',
		);
		const lines = linesOf(saveUnchanged(blank));
		expect(lines).toContain('max-players=');
		expect(lines).toContain('online-mode=');
	});

	it('refuses to save a cleared number or enum that had a value (BUG-033)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE,
			serverProperties().featuredProperties,
		);
		const save = (patch: Record<string, string>) =>
			createServerPropertiesContent(sourceValues, { ...values, ...patch }, serverProperties());

		expect(() => save({ 'server-port': '' })).toThrow('Server port must be a whole number.');
		expect(() => save({ 'max-players': '  ' })).toThrow('Max players must be a whole number.');
		expect(() => save({ 'view-distance': '' })).toThrow('View distance must be a whole number.');
		expect(() => save({ 'spawn-protection': '' })).toThrow('Spawn protection must be a whole number.');
		expect(() => save({ gamemode: '' })).toThrow('Gamemode must be one of the supported options.');
	});

	it('still saves cleared text fields as blank (BUG-033)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			FULL_FILE.replace('server-ip=', 'server-ip=10.0.0.5'),
			serverProperties().featuredProperties,
		);
		const lines = linesOf(
			createServerPropertiesContent(
				sourceValues,
				{ ...values, motd: '', 'server-ip': '', 'level-name': '' },
				serverProperties(),
			),
		);
		expect(lines).toContain('motd=');
		expect(lines).toContain('server-ip=');
		expect(lines).toContain('level-name=');
	});

	it('still validates a featured key the user fills in on a file that lacked it (BUG-001)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			'motd=x',
			serverProperties().featuredProperties,
		);
		const save = (patch: Record<string, string>) =>
			createServerPropertiesContent(sourceValues, { ...values, ...patch }, serverProperties());
		expect(() => save({ gamemode: 'hardcore' })).toThrow('Gamemode must be one of the supported options.');
		expect(() => save({ 'server-port': '0' })).toThrow('Server port must be between 1 and 65535.');
		expect(linesOf(save({ 'max-players': ' 08 ', gamemode: 'creative' }))).toEqual([
			'motd=x',
			'max-players=8',
			'gamemode=creative',
			'',
		]);
	});

	const LEGACY_FILE = FULL_FILE.replace('gamemode=survival', 'gamemode=0').replace('difficulty=easy', 'difficulty=1');

	it('keeps a pre-1.14 numeric gamemode/difficulty as written when saving an unrelated edit (BUG-002)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			LEGACY_FILE,
			serverProperties().featuredProperties,
		);
		const lines = linesOf(
			createServerPropertiesContent(sourceValues, { ...values, 'white-list': 'true' }, serverProperties()),
		);
		expect(lines).toContain('gamemode=0');
		expect(lines).toContain('difficulty=1');
		expect(lines).toContain('white-list=true');
		expect(saveUnchanged(LEGACY_FILE)).toBe(saveUnchanged(saveUnchanged(LEGACY_FILE)));
	});

	it('shows a numeric gamemode/difficulty as its named option and saves a new pick as a number (BUG-002)', () => {
		const { sourceValues, values } = parseServerPropertiesEditorState(
			LEGACY_FILE,
			serverProperties().featuredProperties,
		);
		expect(values.gamemode).toBe('survival');
		expect(values.difficulty).toBe('easy');
		const lines = linesOf(
			createServerPropertiesContent(
				sourceValues,
				{ ...values, gamemode: 'creative', difficulty: 'hard' },
				serverProperties(),
			),
		);
		expect(lines).toContain('gamemode=1');
		expect(lines).toContain('difficulty=3');
	});

	it('keeps an unrecognized enum value the user did not touch instead of refusing to save (BUG-002)', () => {
		const odd = FULL_FILE.replace('difficulty=easy', 'difficulty=7');
		const { sourceValues, values } = parseServerPropertiesEditorState(odd, serverProperties().featuredProperties);
		const save = (patch: Record<string, string>) =>
			createServerPropertiesContent(sourceValues, { ...values, ...patch }, serverProperties());
		expect(linesOf(save({ 'white-list': 'true' }))).toContain('difficulty=7');
		expect(linesOf(save({ difficulty: 'normal' }))).toContain('difficulty=normal');
	});
	it('keeps the RCON keys mserve manages as the file has them, ignoring edits (BUG-028)', () => {
		const withRcon = `${FULL_FILE}\nenable-rcon=true\nbroadcast-rcon-to-ops=false`;
		const { sourceValues, values } = parseServerPropertiesEditorState(
			withRcon,
			serverProperties().featuredProperties,
		);
		const lines = linesOf(
			createServerPropertiesContent(
				sourceValues,
				{ ...values, 'enable-rcon': 'false', 'broadcast-rcon-to-ops': 'true', 'level-name': 'other' },
				serverProperties(),
			),
		);
		expect(lines).toContain('enable-rcon=true');
		expect(lines).toContain('broadcast-rcon-to-ops=false');
		expect(lines).toContain('level-name=other');
		expect(isMserveManagedPropertyKey('Enable-RCON')).toBe(true);
		expect(isMserveManagedPropertyKey('rcon.port')).toBe(false);

		// With RCON turned off for the server, they save like any other key.
		const unmanaged = linesOf(
			createServerPropertiesContent(
				sourceValues,
				{ ...values, 'enable-rcon': 'false', 'broadcast-rcon-to-ops': 'true' },
				serverProperties(),
				false,
			),
		);
		expect(unmanaged).toContain('enable-rcon=false');
		expect(unmanaged).toContain('broadcast-rcon-to-ops=true');
	});
});

describe('parsePropertyNumber (characterization)', () => {
	const property = (key: string, label = 'Value') =>
		serverProperties().featuredProperties.find((entry) => entry.key === key) ?? {
			key,
			label,
			description: '',
			type: 'number' as const,
		};

	it('rejects an empty value instead of reading it as 0 (BUG-033, BUG-062)', () => {
		expect(() => parsePropertyNumber(property('max-players'), '')).toThrow('Max players must be a whole number.');
		expect(() => parsePropertyNumber(property('max-players'), '   ')).toThrow('Max players must be a whole number.');
	});

	it('accepts any JS integer literal and writes it in decimal', () => {
		expect(parsePropertyNumber(property('max-players'), '0x1F')).toBe('31');
		expect(parsePropertyNumber(property('max-players'), '2e2')).toBe('200');
		expect(parsePropertyNumber(property('max-players'), '+7')).toBe('7');
		expect(parsePropertyNumber(property('max-players'), '3.0')).toBe('3');
	});

	it('uses the property label in generic errors', () => {
		expect(() => parsePropertyNumber(property('custom-key', 'Custom'), '-2')).toThrow(
			'Custom must be 0 or greater.',
		);
		expect(() => parsePropertyNumber(property('custom-key', 'Custom'), 'Infinity')).toThrow(
			'Custom must be a whole number.',
		);
	});
});
