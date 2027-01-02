import { describe, expect, it } from 'vitest';

import { getEditorLinesFromValue, serializeLines } from '@/components/motd-editor/serialize';

import {
	applyMotdAlignment,
	baseMotdStyle,
	getEditableAmpersandMotdValue,
	getEditableMotdValue,
	getStoredLiteralMotdValue,
	getStoredAmpersandMotdValue,
	getStoredMotdValue,
	parseMotdPreviewLines,
	stripMotdAlignmentEscape,
} from './motd-format';

const SECTION = '§';

describe('legacy MOTD store/load round-trip (server.properties)', () => {
	it('joins two editor lines onto one physical line with a literal \\n', () => {
		const editable = `${SECTION}cHello\nWorld`;
		const stored = getStoredMotdValue(editable, 'legacy');

		// No real newline in the stored value.
		expect(stored.includes('\n')).toBe(false);
		// Literal backslash-n separates the lines, section sign is escaped.
		expect(stored).toBe('\\u00A7cHello\\u00A7r\\nWorld');
	});

	it('escapes every non-ASCII character, not only the section sign', () => {
		const escape = (hex: string) => `\\u${hex}`;
		const stored = `Caf${escape('00E9')} ${escape('D83D')}${escape('DE42')}`;

		expect(getStoredMotdValue('Caf\u{e9} \u{1F642}', 'legacy')).toBe(stored);
		// Lowercase escapes (as other tools write them) decode too.
		expect(getEditableMotdValue(stored.toLowerCase().replace('caf', 'Caf'), 'legacy')).toBe(
			'Caf\u{e9} \u{1F642}',
		);
	});

	it('restores the two lines from the stored literal \\n', () => {
		const stored = '\\u00A7cHello\\nWorld';
		const editable = getEditableMotdValue(stored, 'legacy');
		expect(editable).toBe(`${SECTION}cHello\nWorld`);
		expect(editable.split('\n')).toHaveLength(2);
	});

	it('protects a centered first line with a leading backslash', () => {
		const editable = `          ${SECTION}9${SECTION}otest\n          test`;
		const stored = getStoredMotdValue(editable, 'legacy');
		expect(stored.startsWith('\\ ')).toBe(true); // backslash then the kept spaces
		expect(stored.includes('\n')).toBe(false);

		// Loading keeps the backslash so the source editor can show it, and the
		// visible spaces are preserved exactly.
		const loaded = getEditableMotdValue(stored, 'legacy');
		expect(loaded).toBe(`\\${editable}`);
		expect(stripMotdAlignmentEscape(loaded.split('\n')[0])).toBe(`          ${SECTION}9${SECTION}otest`);

		// Re-storing the loaded value is idempotent (no second backslash).
		expect(getStoredMotdValue(loaded, 'legacy')).toBe(stored);
	});

	// BUG-018: Minecraft parses both lines as one legacy string, so a color or
	// decoration active at the end of line 1 would carry into line 2 (and onto its
	// alignment padding). The preview renders line 2 from the base style, so the
	// stored value must reset formatting before the line break.
	it('resets formatting with §r before the line break so line 1 does not carry into line 2', () => {
		expect(getStoredMotdValue(`${SECTION}aHello\nWorld`, 'legacy')).toBe('\\u00A7aHello\\u00A7r\\nWorld');
		// A plain first line has nothing to carry, so it stays as written.
		expect(getStoredMotdValue('Hello\nWorld', 'legacy')).toBe('Hello\\nWorld');
		// A single line has no break to protect.
		expect(getStoredMotdValue(`${SECTION}aHello`, 'legacy')).toBe('\\u00A7aHello');
		// A code typed as an escape counts too.
		expect(getStoredMotdValue('\\u00A7aHello\nWorld', 'legacy')).toBe('\\u00A7aHello\\u00A7r\\nWorld');
		// A trailing lone section sign is left alone rather than turned into a visible `r`.
		expect(getStoredMotdValue(`Hello${SECTION}\nWorld`, 'legacy')).toBe('Hello\\u00A7\\nWorld');
	});

	it('strips the line-break §r on load so the editor round-trips unchanged', () => {
		const editable = `${SECTION}aHello\nWorld`;
		const stored = getStoredMotdValue(editable, 'legacy');
		expect(getEditableMotdValue(stored, 'legacy')).toBe(editable);
		// Uppercase or a raw section sign (written by other tools) load the same way.
		expect(getEditableMotdValue(`${SECTION}aHello${SECTION}R\\nWorld`, 'legacy')).toBe(editable);

		// A §r the user typed at the end of line 1 survives a load/store cycle.
		const explicitReset = `${SECTION}aHello${SECTION}r\nWorld`;
		const reloaded = getEditableMotdValue(getStoredMotdValue(explicitReset, 'legacy'), 'legacy');
		expect(reloaded).toBe(explicitReset);
	});

	it('leaves no style active at the end of stored line 1, matching the line 2 preview', () => {
		const stored = getStoredMotdValue(`${SECTION}a${SECTION}nHello\nWorld`, 'legacy');
		const [storedLine1] = getEditableMotdValue(stored, 'legacy').split('\n');
		// What Minecraft carries into line 2: the style a character right after the
		// stored line 1 (codes included) would get.
		const storedLine1Codes = stored.split('\\n')[0].replace(/\\u00A7/g, SECTION);
		expect(storedLine1).toBe(`${SECTION}a${SECTION}nHello`);
		const runs = parseMotdPreviewLines(`${storedLine1Codes}X`, 'legacy')[0];
		const carried = runs[runs.length - 1];
		expect(carried?.text).toBe('X');
		expect(carried?.style).toEqual(baseMotdStyle());
	});

	it('does not double-escape an already-escaped value', () => {
		const editable = `\\          ${SECTION}9text`;
		const stored = getStoredMotdValue(editable, 'legacy');
		expect(stored.startsWith('\\\\')).toBe(false);
		expect(stored.startsWith('\\ ')).toBe(true);
	});
});

describe('alignment backslash is hidden in the preview but produced for storage', () => {
	it('strips the leading backslash from the visible first line', () => {
		const value = `\\          ${SECTION}9hi`;
		const [firstLine] = parseMotdPreviewLines(value, 'legacy');
		const text = firstLine.map((run) => run.text).join('');
		expect(text.startsWith('\\')).toBe(false);
		expect(text).toBe('          hi');
	});

	it('center alignment adds spaces and the protective backslash', () => {
		const aligned = applyMotdAlignment('hi', 'legacy', 'center');
		expect(aligned.startsWith('\\ ')).toBe(true);
		// Stored form keeps it on one physical line.
		expect(getStoredMotdValue(aligned, 'legacy').includes('\n')).toBe(false);
	});

	it('right alignment can push short text far past 44 characters of spaces', () => {
		const aligned = applyMotdAlignment('a', 'legacy', 'right');
		const visible = stripMotdAlignmentEscape(aligned);
		const leadingSpaces = visible.length - visible.replace(/^ +/, '').length;
		expect(leadingSpaces).toBeGreaterThan(44);
		expect(leadingSpaces).toBeLessThanOrEqual(66);
	});
});

describe('minimessage MOTD is unaffected by the legacy escaping', () => {
	it('keeps real newlines for the TOML serializer and adds no backslash', () => {
		const editable = '<blue>Hello\nWorld';
		const stored = getStoredMotdValue(editable, 'minimessage');
		expect(stored).toBe('<blue>Hello\nWorld');
		expect(getEditableMotdValue(stored, 'minimessage')).toBe(editable);
	});
});

describe('MiniMessage preview closing tags', () => {
	const runStyles = (value: string) =>
		parseMotdPreviewLines(value, 'minimessage')[0].map((run) => ({
			text: run.text,
			bold: run.style.bold,
			italic: run.style.italic,
		}));

	it('</italic> closes only the italic frame', () => {
		expect(runStyles('<bold>a<italic>b</italic>c')).toEqual([
			{ text: 'a', bold: true, italic: false },
			{ text: 'b', bold: true, italic: true },
			{ text: 'c', bold: true, italic: false },
		]);
	});

	it('</bold> closes the bold frame and anything opened inside it', () => {
		expect(runStyles('<italic>a<bold>b</bold>c')).toEqual([
			{ text: 'a', bold: false, italic: true },
			{ text: 'b', bold: true, italic: true },
			{ text: 'c', bold: false, italic: true },
		]);
		expect(runStyles('<bold>a<italic>b</bold>c')[2]).toEqual({
			text: 'c',
			bold: false,
			italic: false,
		});
	});

	it('maps named and British-spelled colors', () => {
		const [run] = parseMotdPreviewLines('<dark_grey>x', 'minimessage')[0];
		expect(run.style.color).toBe('#555555');
		const [legacy] = parseMotdPreviewLines('§ax', 'legacy')[0];
		expect(legacy.style.color).toBe('#55ff55');
	});
});

// BUG-036: MiniMessage parses the whole MOTD as one string and a newline is plain
// text in it, so a tag left open on line 1 still applies to line 2.
describe('MiniMessage tags left open on line 1', () => {
	const lineTwo = (value: string) => parseMotdPreviewLines(value, 'minimessage')[1];

	it('carry into line 2 of the preview', () => {
		expect(lineTwo('<red><bold>Hello\nWorld')).toEqual([
			{
				text: 'World',
				style: {
					...baseMotdStyle(),
					color: '#ff5555',
					colorToken: 'red',
					bold: true,
				},
			},
		]);
		expect(lineTwo('<red>Hello<newline>World')[0].style.color).toBe('#ff5555');
		expect(lineTwo('<rainbow>Hello\nWorld')[0].effect?.type).toBe('rainbow');
		// A tag opened on line 1 can be closed on line 2.
		expect(lineTwo('<red>Hello\nWor</red>ld').map((run) => run.style.color)).toEqual([
			'#ff5555',
			undefined,
		]);
	});

	it('do not carry once they are closed or reset', () => {
		expect(lineTwo('<red>Hello</red>\nWorld')[0].style).toEqual(baseMotdStyle());
		expect(lineTwo('<red><bold>Hello<reset>\nWorld')[0].style).toEqual(baseMotdStyle());
	});

	it('count toward the width and padding of line 2 when aligning', () => {
		// Line 2 is 5 bold glyphs (35px), padded with bold spaces (5px): 114.5 / 5.
		expect(applyMotdAlignment('<bold>Hello\nWorld', 'minimessage', 'center', 1).split('\n')[1]).toBe(
			`${' '.repeat(22)}World`,
		);
		// Closed on line 1: 5 normal glyphs (30px), normal spaces (4px): 117 / 4.
		expect(
			applyMotdAlignment('<bold>Hello</bold>\nWorld', 'minimessage', 'center', 1).split('\n')[1],
		).toBe(`${' '.repeat(29)}World`);
	});

	it('leave legacy line 2 starting from the base style', () => {
		const value = `${SECTION}c${SECTION}lHello\nWorld`;
		expect(parseMotdPreviewLines(value, 'legacy')[1][0].style).toEqual(baseMotdStyle());
		expect(applyMotdAlignment(value, 'legacy', 'center', 1).split('\n')[1]).toBe(
			`${' '.repeat(29)}World`,
		);
	});
});

describe('aligning only the active line', () => {
	it('pads line 1 and leaves line 2 as written when the caret is on line 1', () => {
		const [first, second] = applyMotdAlignment('Hello\nWorld', 'minimessage', 'center', 0).split('\n');
		expect(first).toBe(`${' '.repeat(29)}Hello`);
		expect(second).toBe('World');
	});

	it('pads line 2 and leaves line 1 as written when the caret is on line 2', () => {
		const [first, second] = applyMotdAlignment('Hello\nWorld', 'minimessage', 'right', 1).split('\n');
		expect(first).toBe('Hello');
		expect(second).toBe(`${' '.repeat(58)}World`);
	});

	it('aligns the first line when no line is given', () => {
		const [first, second] = applyMotdAlignment('Hello\nWorld', 'minimessage', 'center').split('\n');
		expect(first.startsWith(' ')).toBe(true);
		expect(second).toBe('World');
	});

	it('keeps an already aligned other line untouched', () => {
		const indented = `${' '.repeat(10)}World`;
		const aligned = applyMotdAlignment(`Hello\n${indented}`, 'minimessage', 'center', 0);
		expect(aligned.split('\n')[1]).toBe(indented);
	});

	it('re-aligns a line from its trimmed text', () => {
		const once = applyMotdAlignment('Hello\nWorld', 'minimessage', 'right', 0);
		expect(applyMotdAlignment(once, 'minimessage', 'left', 0)).toBe('Hello\nWorld');
	});

	it('still measures line 2 with the bold it inherits from line 1', () => {
		const [, second] = applyMotdAlignment('<bold>Hello\nWorld', 'minimessage', 'center', 1).split('\n');
		expect(second).toBe(`${' '.repeat(22)}World`);
	});

	it('keeps the properties escape on an aligned first line only', () => {
		const first = applyMotdAlignment('hi\nthere', 'legacy', 'center', 0).split('\n');
		expect(first[0].startsWith('\\ ')).toBe(true);
		expect(first[1]).toBe('there');
		const second = applyMotdAlignment('hi\nthere', 'legacy', 'center', 1).split('\n');
		expect(second[0]).toBe('hi');
		expect(second[1].startsWith(' ')).toBe(true);
		expect(second[1].startsWith('\\')).toBe(false);
	});

	it('returns the value unchanged for a missing line', () => {
		expect(applyMotdAlignment('Hello', 'minimessage', 'center', 1)).toBe('Hello');
	});
});

describe('ampersand MOTD store/load (BungeeCord config.yml)', () => {
	const S = '\u00a7';

	it('reads & codes as section signs and writes them back as &', () => {
		const editable = getEditableAmpersandMotdValue('&1Another &lBungee& server');
		expect(editable).toBe(`${S}1Another ${S}lBungee& server`);
		expect(getStoredAmpersandMotdValue(editable)).toBe('&1Another &lBungee& server');
	});

	it('keeps real line breaks and resets the style before the second line', () => {
		const stored = getStoredAmpersandMotdValue(`${S}cRed\nPlain`);
		expect(stored).toBe('&cRed&r\nPlain');
		expect(getEditableAmpersandMotdValue(stored)).toBe(`${S}cRed\nPlain`);
	});

	it('stores leading spaces literally, with no alignment backslash', () => {
		const editable = getEditableAmpersandMotdValue('    &aCentered');
		expect(editable).toBe(`\\    ${S}aCentered`);
		expect(getStoredAmpersandMotdValue(editable)).toBe('    &aCentered');
	});

	it('leaves an & that is not a code alone', () => {
		expect(getStoredAmpersandMotdValue(getEditableAmpersandMotdValue('Rock & Roll &z'))).toBe('Rock & Roll &z');
	});
});

describe('literal MOTD store (sleeping MOTD, config.yml) (BUG-098)', () => {
	it('stores an escaped section sign as the color the preview shows', () => {
		expect(getStoredLiteralMotdValue('\\u00A7aHello')).toBe(`${SECTION}aHello`);
		expect(getStoredAmpersandMotdValue('\\u00A7aHello\nWorld')).toBe('&aHello&r\nWorld');
	});

	it('leaves the escape in a server.properties value', () => {
		expect(getStoredMotdValue('\\u00A7aHello', 'legacy')).toBe('\\u00A7aHello');
	});
});

describe('aligning MiniMessage lines split by <newline> (BUG-100)', () => {
	const align = (value: string, alignment: 'left' | 'center' | 'right', line: number) =>
		applyMotdAlignment(value, 'minimessage', alignment, line);
	// One glyph (6px) centered: 129 / 4. Bold (7px): 128.5 / 5.
	const pad = ' '.repeat(32);
	const boldPad = ' '.repeat(25);

	it.each(['<newline>', '<br>', '< NewLine >', '\n'])('aligns each line and keeps %j', (separator) => {
		const value = `A${separator}B`;
		expect(align(value, 'center', 0)).toBe(`${pad}A${separator}B`);
		expect(align(value, 'center', 1)).toBe(`A${separator}${pad}B`);

		const both = align(align(value, 'center', 0), 'center', 1);
		expect(both).toBe(`${pad}A${separator}${pad}B`);
		expect(align(align(both, 'center', 0), 'center', 1)).toBe(both);
		expect(align(align(both, 'left', 0), 'left', 1)).toBe(value);
	});

	it('measures the second line with bold carried over <newline>', () => {
		expect(align('<bold>A<newline>B', 'center', 1)).toBe(`<bold>A<newline>${boldPad}B`);
	});

	it('aligns every line of the source field that holds the caret', () => {
		const inField = (value: string, line: number) =>
			applyMotdAlignment(value, 'minimessage', 'center', line, true);
		expect(inField('A<newline>B', 0)).toBe(`${pad}A<newline>${pad}B`);
		expect(inField('A\nB', 1)).toBe(`A\n${pad}B`);
		// Past the second line nothing is shown, so it is left as written.
		expect(inField('A<newline>B\nC', 1)).toBe('A<newline>B\nC');
	});
});

describe('escaped MiniMessage line tags (BUG-134)', () => {
	const lineTexts = (value: string) =>
		parseMotdPreviewLines(value, 'minimessage').map((runs) => runs.map((run) => run.text).join(''));

	it.each(['<newline>', '<br>'])('shows an escaped %s as text, with no line break (BUG-134)', (tag) => {
		expect(lineTexts(`A\\${tag}B`)).toEqual([`A${tag}B`]);
		// The backslash before the tag is the escaped one, so the tag still breaks the line.
		expect(lineTexts(`A\\\\${tag}B`)).toEqual(['A\\', 'B']);
		expect(lineTexts(`A\\\\\\${tag}B`)).toEqual([`A\\${tag}B`]);
	});

	it.each(['<newline>', '<br>'])('aligns text around an escaped %s as one line (BUG-134)', (tag) => {
		const value = `A\\${tag}B`;
		const aligned = applyMotdAlignment(value, 'minimessage', 'center', 0);
		expect(aligned.trimStart()).toBe(value);
		expect(aligned).not.toBe(value);
		// There is no second line to align.
		expect(applyMotdAlignment(value, 'minimessage', 'center', 1)).toBe(value);
	});

	it('keeps a typed <newline> as text through the editor (BUG-134)', () => {
		const value = 'A\\<newline>B\nC\\\\';
		expect(serializeLines(getEditorLinesFromValue(value, 'minimessage'), 'minimessage')).toBe(value);
	});
});
