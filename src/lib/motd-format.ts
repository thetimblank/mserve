import { MINI_MESSAGE_LINE_TAG, parseMotdPreviewLines } from './motd-preview';
import {
	applyMotdAlignmentEscape,
	clampMotdLines,
	decodeLegacyMotdText,
	measureMotdRunsWidth,
	MOTD_LINE_PIXEL_BUDGET,
	type MotdAlignment,
	motdCharAdvance,
	type MotdFormat,
	MOTD_MAX_LINES,
	normalizeLineBreaks,
	stripMotdAlignmentEscape,
} from './motd-style';

export {
	applyMotdAlignmentEscape,
	baseMotdStyle,
	hexToRgb,
	measureMotdRunsWidth,
	measureMotdWidth,
	MOTD_COLOR_OPTIONS,
	MOTD_DECORATION_OPTIONS,
	MOTD_LINE_PIXEL_BUDGET,
	MOTD_MAX_LINES,
	MOTD_VISUAL_LINE_WIDTH,
	MOTD_VISUAL_LINE_WIDTH_BOLD,
	type MotdAlignment,
	motdCharAdvance,
	type MotdDecorationKey,
	type MotdFormat,
	type MotdPreviewEffect,
	type MotdPreviewLine,
	type MotdPreviewRun,
	type MotdPreviewStyle,
	stripMotdAlignmentEscape,
} from './motd-style';
export {
	applyMiniMessageTag,
	createMiniMessageStack,
	MINI_MESSAGE_LINE_TAG,
	type MiniMessageFrame,
	parseMotdPreviewLines,
} from './motd-preview';

const isPrintableAscii = (code: number) => code >= 0x20 && code <= 0x7e;

const encodeLegacyMotdText = (value: string) => {
	const decoded = decodeLegacyMotdText(value);
	let output = '';
	// Per UTF-16 code unit, so characters outside the BMP become a surrogate pair.
	for (let index = 0; index < decoded.length; index += 1) {
		const code = decoded.charCodeAt(index);
		output +=
			isPrintableAscii(code) || decoded[index] === '\n'
				? decoded[index]
				: `\\u${code.toString(16).toUpperCase().padStart(4, '0')}`;
	}
	return output;
};

// Minecraft reads both legacy MOTD lines as one string, so a color or decoration
// still active at the end of line 1 would carry into line 2 (and onto its
// alignment padding). The preview and alignment treat each line as starting from
// the base style, so the stored value resets before the break to match. A first
// line without any code has nothing to carry and is stored as written.
const LINE_BREAK_RESET = /§r\n/i;

const addLineBreakReset = (value: string) => {
	const breakIndex = value.indexOf('\n');
	if (breakIndex === -1) return value;
	// Codes may be typed as unicode escapes. A trailing lone `§` would turn the
	// added reset into a visible `r`.
	const firstLine = decodeLegacyMotdText(value.slice(0, breakIndex));
	if (!firstLine.includes('§') || firstLine.endsWith('§')) return value;
	return `${value.slice(0, breakIndex)}§r${value.slice(breakIndex)}`;
};

export const getEditableMotdValue = (value: string, format: MotdFormat) => {
	if (format !== 'legacy') {
		// TOML/MiniMessage round-trips newlines and whitespace through its serializer.
		return clampMotdLines(normalizeLineBreaks(value));
	}

	// server.properties stores both MOTD lines on a single physical line joined by
	// a literal `\n` escape; turn that back into a real newline for editing. The
	// leading alignment backslash is preserved so the source editor can show it.
	// The `§r` that getStoredMotdValue puts before the break is dropped again.
	const withNewlines = decodeLegacyMotdText(value).replace(/\\n/g, '\n').replace(LINE_BREAK_RESET, '\n');
	return clampMotdLines(withNewlines);
};

export const getStoredMotdValue = (value: string, format: MotdFormat) => {
	const clamped = clampMotdLines(normalizeLineBreaks(value));
	if (format !== 'legacy') {
		return clamped;
	}

	// Never write a real newline into server.properties — collapse the two lines
	// onto one physical line with a literal `\n`, and protect leading whitespace on
	// the first line with a backslash so the properties parser keeps it.
	const encoded = encodeLegacyMotdText(addLineBreakReset(clamped)).replace(/\n/g, '\\n');
	return applyMotdAlignmentEscape(encoded);
};

// mserve.json stores a MOTD verbatim — real newlines, real leading spaces, real
// `§`. The editor speaks the server.properties convention instead, where a leading
// backslash escapes indentation, so translate across that boundary.
export const getEditableLiteralMotdValue = (value: string) => {
	const [firstLine = '', ...rest] = clampMotdLines(normalizeLineBreaks(value)).split('\n');
	return [applyMotdAlignmentEscape(firstLine), ...rest].join('\n');
};

export const getStoredLiteralMotdValue = (value: string) => {
	// Nothing reading these files decodes `\u00A7`, so store what the preview shows.
	const [firstLine = '', ...rest] = clampMotdLines(decodeLegacyMotdText(value)).split('\n');
	return [stripMotdAlignmentEscape(firstLine), ...rest].join('\n');
};

// BungeeCord (and Waterfall) read config.yml's motd literally, like mserve.json,
// but with `&` for the section sign: the proxy turns `&` plus a code character
// into the section sign before it sends the message. The editor speaks the
// section sign, so translate.
const AMPERSAND_CODE = /&([0-9a-fk-orx])/gi;
const SECTION_CODE = /\u00a7([0-9a-fk-orx])/gi;

export const getEditableAmpersandMotdValue = (value: string) =>
	getEditableLiteralMotdValue(
		normalizeLineBreaks(value).replace(AMPERSAND_CODE, '\u00a7$1').replace(LINE_BREAK_RESET, '\n'),
	);

export const getStoredAmpersandMotdValue = (value: string) =>
	addLineBreakReset(getStoredLiteralMotdValue(value)).replace(SECTION_CODE, '&$1');

// Splits at the capture group, so the separators stay at the odd positions.
const MINI_MESSAGE_LINE_SEPARATOR = new RegExp(`(\n|${MINI_MESSAGE_LINE_TAG.source})`, 'i');

/**
 * Aligns one line of the MOTD (the first by default) by padding it with spaces.
 * The other line is returned as written. With `sourceLine`, `activeLine` counts
 * real line breaks only (the source editor's fields), so every `<newline>` line
 * in that field is aligned.
 */
export const applyMotdAlignment = (
	value: string,
	format: MotdFormat,
	alignment: MotdAlignment,
	activeLine = 0,
	sourceLine = false,
) => {
	const parts = clampMotdLines(value).split(format === 'minimessage' ? MINI_MESSAGE_LINE_SEPARATOR : /(\n)/);
	const lines = parts.filter((_, index) => index % 2 === 0);
	const separators = parts.filter((_, index) => index % 2 === 1);

	const trimmedLines = lines.map((line, index) =>
		(format === 'legacy' && index === 0 ? stripMotdAlignmentEscape(line) : line).replace(/^[ \t]+/, ''),
	);
	// Both lines are parsed together because line 2 can inherit bold from line 1.
	// The space in front of each line shows how wide its padding spaces will be.
	const previewLines = parseMotdPreviewLines(trimmedLines.map((line) => ` ${line}`).join('\n'), format);

	const alignLine = (index: number) => {
		const trimmedLine = trimmedLines[index];
		if (!trimmedLine) return '';

		// Pad with spaces by pixel width, not character count, so short text can be
		// pushed all the way right (≈66 spaces) and centering stays even.
		const runs = previewLines[index] ?? [];
		const spaceAdvance = motdCharAdvance(' ', Boolean(runs[0]?.style.bold));
		const visibleWidth = measureMotdRunsWidth(runs) - spaceAdvance;
		const padding = Math.max(0, MOTD_LINE_PIXEL_BUDGET - visibleWidth);
		const paddingWidth = alignment === 'center' ? padding / 2 : alignment === 'right' ? padding : 0;
		const spaceCount = Math.floor(paddingWidth / spaceAdvance);
		const prefixed = `${' '.repeat(spaceCount)}${trimmedLine}`;

		return format === 'legacy' && index === 0 ? applyMotdAlignmentEscape(prefixed) : prefixed;
	};

	let field = 0;
	return lines
		.map((line, index) => {
			const isActive = (sourceLine ? field : index) === activeLine;
			const separator = separators[index] ?? '';
			if (separator === '\n') field += 1;
			// Lines past the second are never shown, so there is nothing to measure.
			return `${isActive && index < MOTD_MAX_LINES ? alignLine(index) : line}${separator}`;
		})
		.join('');
};
