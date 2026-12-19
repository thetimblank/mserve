import { describe, expect, it } from 'vitest';
import { parse } from 'yaml';

import {
	BUNGEE_DEFAULT_MOTD,
	BungeeConfigPatchError,
	patchBungeeListenersMotd,
	quoteYamlString,
	readBungeeListenerMotds,
} from './bungee-config-yaml';

// The layout BungeeCord itself writes (snakeyaml, block style, list items at the parent's indent).
const BUNGEE_DEFAULT = [
	'# BungeeCord config',
	'player_limit: -1',
	'listeners:',
	'- query_port: 25577',
	"  motd: '&1Another Bungee server'",
	'  tab_list: GLOBAL_PING',
	'  forced_hosts:',
	'    pvp.md-5.net: pvp',
	'  priorities:',
	'  - lobby',
	'  host: 0.0.0.0:25577',
	'timeout: 30000',
	'',
].join('\n');

const listenerMotds = (content: string) =>
	(parse(content) as { listeners: Array<{ motd?: unknown }> }).listeners.map((listener) => listener.motd);

/** Lines of `after` that differ from `before`, which must have the same line count. */
const changedLines = (before: string, after: string) => {
	const left = before.split('\n');
	const right = after.split('\n');
	expect(right).toHaveLength(left.length);
	return right.flatMap((line, index) => (line === left[index] ? [] : [[index, line] as const]));
};

describe('readBungeeListenerMotds', () => {
	it('reads the motd of every listener, with the default for one that has none', () => {
		const content = [
			'listeners:',
			"- motd: '&aFirst'",
			'  host: 0.0.0.0:25577',
			'- host: 0.0.0.0:25578',
			'',
		].join('\n');

		expect(readBungeeListenerMotds(content)).toEqual(['&aFirst', BUNGEE_DEFAULT_MOTD]);
	});

	it('refuses a file without listeners', () => {
		expect(() => readBungeeListenerMotds('timeout: 30000\n')).toThrow(BungeeConfigPatchError);
		expect(() => readBungeeListenerMotds('listeners: []\n')).toThrow(BungeeConfigPatchError);
	});
});

describe('patchBungeeListenersMotd', () => {
	it('changes only the motd line of a single listener', () => {
		const patched = patchBungeeListenersMotd(BUNGEE_DEFAULT, '&cHello');

		expect(changedLines(BUNGEE_DEFAULT, patched)).toEqual([[4, "  motd: '&cHello'"]]);
		expect(listenerMotds(patched)).toEqual(['&cHello']);
	});

	it('sets the same message on every listener, whatever their indentation', () => {
		const content = [
			'listeners:',
			'  - host: 0.0.0.0:25577',
			'    motd: "&1One"',
			'    priorities:',
			'      - lobby',
			'  -   motd: Two',
			'      host: 0.0.0.0:25578',
			'  -',
			'    # The third listener',
			'    motd: >',
			'      folded',
			'      text',
			'    host: 0.0.0.0:25579',
			'groups: {}',
			'',
		].join('\n');

		const patched = patchBungeeListenersMotd(content, '&eSame');

		expect(listenerMotds(patched)).toEqual(['&eSame', '&eSame', '&eSame']);
		expect(patched.split('\n')).toEqual([
			'listeners:',
			'  - host: 0.0.0.0:25577',
			"    motd: '&eSame'",
			'    priorities:',
			'      - lobby',
			"  -   motd: '&eSame'",
			'      host: 0.0.0.0:25578',
			'  -',
			'    # The third listener',
			"    motd: '&eSame'",
			'    host: 0.0.0.0:25579',
			'groups: {}',
			'',
		]);
	});

	it('adds motd to a listener that lacks it, after its last entry', () => {
		const content = ['listeners:', '- host: 0.0.0.0:25577', '  priorities:', '  - lobby', '# trailing', 'x: 1'].join(
			'\n',
		);

		const patched = patchBungeeListenersMotd(content, 'Hi');

		expect(patched.split('\n')).toEqual([
			'listeners:',
			'- host: 0.0.0.0:25577',
			'  priorities:',
			'  - lobby',
			"  motd: 'Hi'",
			'# trailing',
			'x: 1',
		]);
	});

	it('adds a newline to a last line that had none', () => {
		const patched = patchBungeeListenersMotd('listeners:\n- host: 0.0.0.0:25577', 'Hi');

		expect(patched).toBe("listeners:\n- host: 0.0.0.0:25577\n  motd: 'Hi'");
	});

	it('quotes quotes, ampersands, unicode and line breaks so they read back unchanged', () => {
		for (const motd of [
			"It's \"quoted\" & #not a comment",
			'&aLine one\n&bLine two',
			'\u2605 Caf\u00e9 \u{1F600} \u00a7r',
			'  leading and trailing  ',
			'tab\there \\ back',
			'',
		]) {
			const patched = patchBungeeListenersMotd(BUNGEE_DEFAULT, motd);
			expect(listenerMotds(patched)).toEqual([motd]);
			expect(changedLines(BUNGEE_DEFAULT, patched).map(([index]) => index)).toEqual([4]);
		}
	});

	it('keeps CRLF line endings and the rest of the file byte for byte', () => {
		const crlf = BUNGEE_DEFAULT.replace(/\n/g, '\r\n');

		const patched = patchBungeeListenersMotd(crlf, '&aLine one\n&bLine two');

		expect(patched).toBe(crlf.replace("  motd: '&1Another Bungee server'", '  motd: "&aLine one\\n&bLine two"'));
		expect(listenerMotds(patched)).toEqual(['&aLine one\n&bLine two']);
	});

	it('keeps mixed line endings and a byte order mark as they were', () => {
		const content = "\uFEFFlisteners:\r\n- motd: 'Old'\n  host: x\r\n";

		expect(patchBungeeListenersMotd(content, 'New')).toBe("\uFEFFlisteners:\r\n- motd: 'New'\n  host: x\r\n");
	});

	it('keeps a trailing comment on the motd line', () => {
		const content = "listeners:\n- motd: 'It''s # here' # the message\n  host: x\n";

		expect(patchBungeeListenersMotd(content, 'New')).toBe("listeners:\n- motd: 'New' # the message\n  host: x\n");
	});

	it('replaces a motd that spans several lines', () => {
		const content = [
			'listeners:',
			"- motd: '&1A long message that BungeeCord folded onto",
			"    a second line'",
			'  host: x',
			'',
		].join('\n');

		expect(patchBungeeListenersMotd(content, 'Short')).toBe("listeners:\n- motd: 'Short'\n  host: x\n");
	});

	it('refuses layouts it cannot patch line by line', () => {
		for (const content of [
			'listeners: [{motd: a, host: x}]\n',
			'listeners:\n- {motd: a, host: x}\n',
			'base: &base\n  host: x\nlisteners:\n- <<: *base\n  motd: a\n',
			'timeout: 1\n',
		]) {
			expect(() => patchBungeeListenersMotd(content, 'New'), content).toThrow();
		}
	});
});

describe('quoteYamlString', () => {
	it('single-quotes one printable line like BungeeCord, else double-quotes with escapes', () => {
		expect(quoteYamlString("&1It's")).toBe("'&1It''s'");
		expect(quoteYamlString('\u2605 star')).toBe("'\u2605 star'");
		expect(quoteYamlString('a\nb')).toBe('"a\\nb"');
		expect(quoteYamlString('\u0007 "x" \\')).toBe('"\\x07 \\"x\\" \\\\"');
		expect(quoteYamlString('\u2028')).toBe('"\\u2028"');
	});
});
