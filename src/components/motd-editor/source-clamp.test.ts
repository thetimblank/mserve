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
