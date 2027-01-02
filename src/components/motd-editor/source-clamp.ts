/** Keeps raw source lines within the width the game shows. */

import {
	applyMiniMessageTag,
	createMiniMessageStack,
	decodeLegacyMotdText,
	type MiniMessageFrame,
	motdCharAdvance,
	MOTD_LINE_PIXEL_BUDGET,
	MOTD_MAX_LINES,
	type MotdFormat,
	MINI_MESSAGE_LINE_TAG,
} from '@/lib/motd-format';
import { SECTION_SIGN } from './serialize';

// A legacy color/reset code clears active formatting; `§l` turns bold on. Track
// that so the source-editor clamp honours the narrower bold line budget.
const nextLegacyBold = (bold: boolean, code: string) => {
	const lower = code.toLowerCase();
	if (lower === 'l') return true;
	if (lower === 'r' || /[0-9a-f]/.test(lower)) return false;
	return bold;
};

// A typed `\uXXXX` escape, or a single character.
const LEGACY_SOURCE_UNIT = /\\u[0-9a-fA-F]{4}|[\s\S]/g;

const clampRawLegacyLine = (line: string, isFirstLine: boolean) => {
	let output = '';
	let used = 0;
	let bold = false;
	// An escape is measured as the character the preview shows for it, and kept or cut whole.
	const units = Array.from(line.match(LEGACY_SOURCE_UNIT) ?? [], (raw) => ({
		raw,
		char: decodeLegacyMotdText(raw),
	}));

	for (let index = 0; index < units.length; index += 1) {
		const { raw, char } = units[index];
		const next = units[index + 1];

		// The hidden leading alignment backslash is an escape, not visible text.
		if (isFirstLine && index === 0 && char === '\\' && (!next || next.char === ' ' || next.char === '\t')) {
			output += raw;
			continue;
		}

		if (char === SECTION_SIGN && next) {
			output += `${raw}${next.raw}`;
			bold = nextLegacyBold(bold, next.char);
			index += 1;
			continue;
		}

		if (used >= MOTD_LINE_PIXEL_BUDGET) break;

		output += raw;
		used += motdCharAdvance(char, bold);
	}

	return output;
};

// `stack` holds the open tags and is shared by both lines, as in the preview.
// Only text that doesn't fit is left out: the tags after it, and the line a
// `<newline>` starts, stay.
const clampRawMiniMessageLine = (line: string, stack: MiniMessageFrame[]) => {
	let output = '';
	let used = 0;
	const isBold = () => Boolean(stack[stack.length - 1].style.bold);

	for (let index = 0; index < line.length; index += 1) {
		const char = line[index];
		const next = line[index + 1];

		// Any other backslash is shown as typed.
		if (char === '\\' && (next === '<' || next === '\\')) {
			index += 1;
			if (used >= MOTD_LINE_PIXEL_BUDGET) continue;

			output += `${char}${next}`;
			used += motdCharAdvance(next, isBold());
			continue;
		}

		if (char === '<') {
			const closeIndex = line.indexOf('>', index + 1);
			if (closeIndex !== -1) {
				const token = line.slice(index, closeIndex + 1);
				if (MINI_MESSAGE_LINE_TAG.test(token)) used = 0;
				else applyMiniMessageTag(stack, token.slice(1, -1).trim());
				output += token;
				index = closeIndex;
				continue;
			}
		}

		if (used >= MOTD_LINE_PIXEL_BUDGET) continue;

		output += char;
		used += motdCharAdvance(char, isBold());
	}

	return output;
};

export const clampRawSourceValue = (value: string, format: MotdFormat) => {
	const stack = createMiniMessageStack();
	return value
		.replace(/\r\n?/g, '\n')
		.split('\n')
		.slice(0, MOTD_MAX_LINES)
		.map((line, index) =>
			format === 'legacy' ? clampRawLegacyLine(line, index === 0) : clampRawMiniMessageLine(line, stack),
		)
		.join('\n');
};
