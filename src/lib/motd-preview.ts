/** Parses MOTD text into the styled runs the previews and the editor show. */

import {
	baseMotdStyle,
	clampMotdLines,
	cloneStyle,
	decodeLegacyMotdText,
	DECORATION_CODES,
	LEGACY_COLOR_CODES,
	MINI_MESSAGE_COLOR_ALIASES,
	type MotdDecorationKey,
	type MotdFormat,
	type MotdPreviewEffect,
	type MotdPreviewLine,
	type MotdPreviewRun,
	type MotdPreviewStyle,
	normalizeColorToken,
	resolveShadowColor,
	stripMotdAlignmentEscape,
} from './motd-style';

/** `<newline>` and `<br>`, which also start a new line in a MiniMessage MOTD. */
export const MINI_MESSAGE_LINE_TAG = /<\s*(?:newline|br)\s*>/i;

// An escaped `\<` or `\\` (matched so it is skipped), or a line break (captured).
const MINI_MESSAGE_LINE_BREAK = new RegExp(`\\\\[\\\\<]|(\n|${MINI_MESSAGE_LINE_TAG.source})`, 'gi');

/**
 * Splits MiniMessage text at its line breaks: real ones, `<newline>` and `<br>`.
 * `\<newline>` is plain text, while in `\\<newline>` the backslash is the escaped one
 * and the tag still breaks the line. The breaks are kept, at the odd positions.
 */
export const splitMiniMessageLines = (value: string) => {
	const parts: string[] = [];
	let start = 0;
	for (const match of value.matchAll(MINI_MESSAGE_LINE_BREAK)) {
		const lineBreak = match[1];
		if (!lineBreak) continue;
		parts.push(value.slice(start, match.index), lineBreak);
		start = (match.index ?? 0) + lineBreak.length;
	}
	parts.push(value.slice(start));
	return parts;
};

export type MiniMessageFrame = { kind: string; style: MotdPreviewStyle; effect?: MotdPreviewEffect };

const getActiveEffect = (stack: MiniMessageFrame[]) => {
	for (let index = stack.length - 1; index >= 0; index -= 1) {
		if (stack[index].effect) return stack[index].effect;
	}

	return undefined;
};

const popMatchingFrame = (stack: MiniMessageFrame[], matcher: (kind: string) => boolean) => {
	for (let index = stack.length - 1; index > 0; index -= 1) {
		if (matcher(stack[index].kind)) {
			stack.splice(index);
			return;
		}
	}
};

const parseLegacyPreviewLine = (line: string): MotdPreviewLine => {
	const runs: MotdPreviewRun[] = [];
	let style = baseMotdStyle();
	let buffer = '';

	const flush = () => {
		if (!buffer) return;
		runs.push({ text: buffer, style: cloneStyle(style) });
		buffer = '';
	};

	for (let index = 0; index < line.length; index += 1) {
		const char = line[index];
		if (char === '§' && index + 1 < line.length) {
			const code = line[index + 1].toLowerCase();
			const color = LEGACY_COLOR_CODES[code];
			if (color) {
				flush();
				style = {
					color,
					shadowColor: style.shadowColor,
					bold: false,
					italic: false,
					underlined: false,
					strikethrough: false,
					obfuscated: false,
				};
				index += 1;
				continue;
			}

			if (code === 'r') {
				flush();
				style = baseMotdStyle();
				index += 1;
				continue;
			}

			const decoration = DECORATION_CODES[code];
			if (decoration) {
				flush();
				style = { ...style, [decoration]: true };
				index += 1;
				continue;
			}
		}

		buffer += char;
	}

	flush();
	return runs;
};

const parseMiniMessageEffect = (tagName: string, args: string[]): MotdPreviewEffect | null => {
	const tag = args.length > 0 ? `${tagName}:${args.join(':')}` : tagName;

	if (tagName === 'rainbow' || tagName === 'pride') {
		const first = args[0] ?? '';
		const reverse = first.includes('!');
		const phase = Number.parseFloat(first.replace('!', ''));
		return {
			type: 'rainbow',
			colors: [],
			phase: Number.isFinite(phase) ? phase : 0,
			reverse,
			tag,
		};
	}

	if (tagName === 'gradient' || tagName === 'transition') {
		const maybePhase = args[args.length - 1];
		const hasPhase = maybePhase !== undefined && /^-?(?:\d+(?:\.\d+)?|\.\d+)$/.test(maybePhase);
		const phase = hasPhase ? Number.parseFloat(maybePhase ?? '0') : 0;
		const colors = (hasPhase ? args.slice(0, -1) : args)
			.map((entry) => normalizeColorToken(entry))
			.filter((entry): entry is string => Boolean(entry));

		return {
			type: tagName,
			colors: colors.length > 0 ? colors : ['#ffffff'],
			phase: Number.isFinite(phase) ? phase : 0,
			reverse: false,
			tag,
		};
	}

	return null;
};

const parseMiniMessageOpeningTag = (
	tag: string,
):
	| { kind: 'color'; style: MotdPreviewStyle }
	| { kind: 'shadow'; style: MotdPreviewStyle }
	| { kind: MotdDecorationKey; style: MotdPreviewStyle }
	| { kind: 'effect'; style: MotdPreviewStyle; effect: MotdPreviewEffect }
	| null => {
	const lower = tag.trim().toLowerCase();
	if (!lower) return null;

	const parts = lower.split(':');
	const name = parts[0];
	const args = parts.slice(1);

	if (name === 'color' || name === 'colour' || name === 'c') {
		const color = normalizeColorToken(args[0]);
		return color ? { kind: 'color', style: { color, colorToken: args[0] ?? color } } : null;
	}

	if (name.startsWith('#')) {
		const color = normalizeColorToken(name);
		return color ? { kind: 'color', style: { color, colorToken: name } } : null;
	}

	if (MINI_MESSAGE_COLOR_ALIASES.has(name)) {
		const color = normalizeColorToken(name);
		return color ? { kind: 'color', style: { color, colorToken: name } } : null;
	}

	if (name === 'shadow') {
		const color = resolveShadowColor(args[0], args[1] ? Number.parseFloat(args[1]) : 0.25);
		return color ? { kind: 'shadow', style: { shadowColor: color, shadowToken: args[0] } } : null;
	}

	if (name === '!shadow') {
		return { kind: 'shadow', style: { shadowColor: undefined } };
	}

	if (name === 'bold' || name === 'b') {
		return { kind: 'bold', style: { bold: true } };
	}

	if (name === 'italic' || name === 'i' || name === 'em') {
		return { kind: 'italic', style: { italic: true } };
	}

	if (name === 'underlined' || name === 'u') {
		return { kind: 'underlined', style: { underlined: true } };
	}

	if (name === 'strikethrough' || name === 'st') {
		return { kind: 'strikethrough', style: { strikethrough: true } };
	}

	if (name === 'obfuscated' || name === 'obf') {
		return { kind: 'obfuscated', style: { obfuscated: true } };
	}

	const effect = parseMiniMessageEffect(name, args);
	if (effect) {
		return { kind: 'effect', style: {}, effect };
	}

	return null;
};

const closeMiniMessageFrame = (stack: MiniMessageFrame[], name: string) => {
	if (name === 'reset') {
		stack.splice(1);
		return;
	}

	if (name === 'color' || name === 'colour' || name === 'c' || MINI_MESSAGE_COLOR_ALIASES.has(name)) {
		popMatchingFrame(stack, (kind) => kind === 'color');
		return;
	}

	if (name === 'shadow') {
		popMatchingFrame(stack, (kind) => kind === 'shadow');
		return;
	}

	if (name === 'bold' || name === 'b') {
		popMatchingFrame(stack, (kind) => kind === 'bold');
		return;
	}

	if (name === 'italic' || name === 'i' || name === 'em') {
		popMatchingFrame(stack, (kind) => kind === 'italic');
		return;
	}

	if (name === 'underlined' || name === 'u') {
		popMatchingFrame(stack, (kind) => kind === 'underlined');
		return;
	}

	if (name === 'strikethrough' || name === 'st') {
		popMatchingFrame(stack, (kind) => kind === 'strikethrough');
		return;
	}

	if (name === 'obfuscated' || name === 'obf') {
		popMatchingFrame(stack, (kind) => kind === 'obfuscated');
		return;
	}

	if (name === 'gradient' || name === 'transition' || name === 'rainbow' || name === 'pride') {
		popMatchingFrame(stack, (kind) => kind === 'effect');
	}
};

export const createMiniMessageStack = (): MiniMessageFrame[] => [{ kind: 'base', style: baseMotdStyle() }];

/**
 * Applies one tag (without its angle brackets) to the open tags. `beforeChange`
 * runs first when the tag changes them.
 */
export const applyMiniMessageTag = (stack: MiniMessageFrame[], rawTag: string, beforeChange?: () => void) => {
	const lower = rawTag.trim().toLowerCase();

	if (lower === 'reset') {
		beforeChange?.();
		stack.splice(1);
		return;
	}

	if (lower.startsWith('/')) {
		beforeChange?.();
		closeMiniMessageFrame(stack, lower.slice(1).split(':')[0].trim());
		return;
	}

	const parsed = parseMiniMessageOpeningTag(rawTag);
	if (!parsed) return;

	beforeChange?.();
	const { style } = stack[stack.length - 1];
	if (parsed.kind === 'effect') {
		stack.push({ kind: 'effect', style: cloneStyle(style), effect: parsed.effect });
	} else {
		stack.push({ kind: parsed.kind, style: { ...style, ...parsed.style } });
	}
};

// Updates `stack` in place: MiniMessage treats a newline as plain text, so the
// tags still open at the end of a line also apply to the next one.
const parseMiniMessagePreviewLine = (line: string, stack: MiniMessageFrame[]): MotdPreviewLine => {
	const runs: MotdPreviewRun[] = [];
	let buffer = '';

	const flush = () => {
		if (!buffer) return;
		runs.push({
			text: buffer,
			style: cloneStyle(stack[stack.length - 1].style),
			effect: getActiveEffect(stack),
		});
		buffer = '';
	};

	for (let index = 0; index < line.length; index += 1) {
		const char = line[index];

		if (char === '\\' && index + 1 < line.length) {
			const nextChar = line[index + 1];
			if (nextChar === '<' || nextChar === '\\') {
				buffer += nextChar;
				index += 1;
				continue;
			}
		}

		if (char === '<') {
			const closeIndex = line.indexOf('>', index + 1);
			if (closeIndex === -1) {
				buffer += char;
				continue;
			}

			const rawToken = line.slice(index, closeIndex + 1);
			const rawTag = rawToken.slice(1, -1).trim();
			const lower = rawTag.toLowerCase();

			if (!lower) {
				index = closeIndex;
				continue;
			}

			if (lower === 'newline' || lower === 'br') {
				buffer += '\n';
			} else {
				applyMiniMessageTag(stack, rawTag, flush);
			}
			index = closeIndex;
			continue;
		}

		buffer += char;
	}

	flush();
	return runs;
};

export const parseMotdPreviewLines = (value: string, format: MotdFormat): MotdPreviewLine[] => {
	const normalized = format === 'legacy' ? decodeLegacyMotdText(value) : value;
	const previewValue =
		format === 'minimessage'
			? splitMiniMessageLines(normalized)
					.filter((_, index) => index % 2 === 0)
					.join('\n')
			: normalized;
	const lines = clampMotdLines(previewValue).split('\n');

	if (format === 'minimessage') {
		const stack = createMiniMessageStack();
		return lines.map((line) => parseMiniMessagePreviewLine(line, stack));
	}

	// The first line's alignment backslash is an escape, not visible content.
	return lines.map((line, index) =>
		parseLegacyPreviewLine(index === 0 ? stripMotdAlignmentEscape(line) : line),
	);
};
