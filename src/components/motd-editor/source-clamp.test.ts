import { describe, expect, it } from 'vitest';

import { clampRawSourceValue } from './source-clamp';

// The line budget is 264px: 44 normal glyphs (6px) or 38 bold ones (7px).
const long = 'x'.repeat(60);
const lineTwo = (lineOne: string) =>
	clampRawSourceValue(`${lineOne}\n${long}`, 'minimessage').split('\n')[1];

describe('MiniMessage source length limit', () => {
	it.each(['<bold>a', '<b>a', '<red><bold>a', '<bold>a</italic>'])(
		'cuts line 2 at the bold width after %s (BUG-099)',
		(lineOne) => {
			expect(lineTwo(lineOne)).toHaveLength(38);
		},
	);

	it.each(['<bold>a</bold>', '<b>a</b>', '<bold>a<reset>', '<red><bold>a</red>', 'a'])(
		'uses the normal width for line 2 after %s (BUG-099)',
		(lineOne) => {
			expect(lineTwo(lineOne)).toHaveLength(44);
		},
	);

	it('gives the text after <newline> its own line, keeping the open bold (BUG-099)', () => {
		expect(clampRawSourceValue(`<bold>Hello<newline>${long}`, 'minimessage')).toBe(
			`<bold>Hello<newline>${'x'.repeat(38)}`,
		);
	});
});

describe('legacy source length limit with typed escapes (BUG-134)', () => {
	const clamp = (value: string) => clampRawSourceValue(value, 'legacy');

	it.each(['\\u00A7a', '\\u00a7A', '\u00a7\\u0061', '\\u00A7\\u0061'])(
		'gives %s no width (BUG-134)',
		(code) => {
			expect(clamp(`${code}${long}`)).toBe(`${code}${'x'.repeat(44)}`);
		},
	);

	it('turns bold on through an escaped code (BUG-134)', () => {
		expect(clamp(`\\u00A7l${long}`)).toBe(`\\u00A7l${'x'.repeat(38)}`);
	});

	it('counts an escaped letter as one character and never cuts an escape in half (BUG-134)', () => {
		const line = 'x'.repeat(43);
		expect(clamp(`${line}\\u00E9`)).toBe(`${line}\\u00E9`);
		expect(clamp(`${line}x\\u00E9`)).toBe(`${line}x`);
	});
});

describe('MiniMessage source length limit with escaped line tags', () => {
	it.each(['\\<newline>', '\\<br>'])('counts %s as text on the same line (BUG-134)', (tag) => {
		// The backslash takes no width; the rest of the tag is shown.
		const shown = tag.length - 1;
		expect(clampRawSourceValue(`${tag}${long}`, 'minimessage')).toBe(`${tag}${'x'.repeat(44 - shown)}`);
	});

	it('starts a new line at a tag after an escaped backslash (BUG-134)', () => {
		expect(clampRawSourceValue(`a\\\\<newline>${long}`, 'minimessage')).toBe(
			`a\\\\<newline>${'x'.repeat(44)}`,
		);
	});
});

describe('a full MiniMessage line (BUG-138)', () => {
	const full = 'x'.repeat(44);
	const clamp = (value: string) => clampRawSourceValue(value, 'minimessage');

	it.each(['<newline>', '<br>'])('loses only what does not fit before %s, not the line after it', (tag) => {
		expect(clamp(`${full}${tag}World`)).toBe(`${full}${tag}World`);
		expect(clamp(`${full}y${tag}World`)).toBe(`${full}${tag}World`);
	});

	it.each(['<', '<bold'])('keeps the next line while the tag %s is being typed before it', (typed) => {
		expect(clamp(`${full}${typed}<newline>World`)).toBe(`${full}${typed}<newline>World`);
	});

	it('keeps the tags after the cut, so the text after them looks the same', () => {
		expect(clamp(`<bold>${long}</bold><newline>${long}`)).toBe(
			`<bold>${'x'.repeat(38)}</bold><newline>${full}`,
		);
	});

	it('counts both characters of a backslash that escapes nothing', () => {
		expect(clamp(`\\a${long}`)).toBe(`\\a${'x'.repeat(42)}`);
		expect(clamp(`\\<${long}`)).toBe(`\\<${'x'.repeat(43)}`);
		expect(clamp(`\\\\${long}`)).toBe(`\\\\${'x'.repeat(43)}`);
	});
});
