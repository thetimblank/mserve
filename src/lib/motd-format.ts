export type MotdFormat = 'legacy' | 'minimessage';

export type MotdAlignment = 'left' | 'center' | 'right';

export type MotdDecorationKey = 'bold' | 'italic' | 'underlined' | 'strikethrough' | 'obfuscated';

export type MotdPreviewEffect = {
	type: 'gradient' | 'rainbow' | 'transition';
	colors: string[];
	phase: number;
	reverse: boolean;
	tag?: string;
};

export type MotdPreviewStyle = {
	color?: string;
	colorToken?: string;
	shadowColor?: string;
	shadowToken?: string;
	bold?: boolean;
	italic?: boolean;
	underlined?: boolean;
	strikethrough?: boolean;
	obfuscated?: boolean;
};

export type MotdPreviewRun = {
	text: string;
	style: MotdPreviewStyle;
	effect?: MotdPreviewEffect;
};

export type MotdPreviewLine = MotdPreviewRun[];

export const MOTD_MAX_LINES = 2;
export const MOTD_VISUAL_LINE_WIDTH = 44;
export const MOTD_VISUAL_LINE_WIDTH_BOLD = 38;

// Minecraft's default font is not monospace and the server-list MOTD area is a
// fixed pixel width. A normal glyph advances 6px, a space 4px, and bold adds 1px
// per glyph. That budget is what lets 44 normal chars, 38 bold chars, or 66
// spaces each fill exactly one line — so we measure widths instead of counting
// characters when clamping, aligning, and reporting line lengths.
const MOTD_CHAR_ADVANCE = 6;
const MOTD_SPACE_ADVANCE = 4;
const MOTD_BOLD_EXTRA_ADVANCE = 1;
export const MOTD_LINE_PIXEL_BUDGET = MOTD_VISUAL_LINE_WIDTH * MOTD_CHAR_ADVANCE; // 264

export const motdCharAdvance = (char: string, bold = false) => {
	const base = char === ' ' ? MOTD_SPACE_ADVANCE : MOTD_CHAR_ADVANCE;
	return bold ? base + MOTD_BOLD_EXTRA_ADVANCE : base;
};

export const measureMotdWidth = (text: string, bold = false) => {
	let width = 0;
	for (const char of text) {
		width += motdCharAdvance(char, bold);
	}
	return width;
};

export const measureMotdRunsWidth = (runs: MotdPreviewRun[]) =>
	runs.reduce((width, run) => width + measureMotdWidth(run.text, Boolean(run.style.bold)), 0);

// Java `.properties` strips leading whitespace from a value, so a centered or
// right-aligned first line must be protected with a leading backslash. That
// backslash is part of the stored (and source-editor) representation but is
// hidden from the visual editor.
export const stripMotdAlignmentEscape = (line: string) =>
	line.startsWith('\\') && (line.length === 1 || line[1] === ' ' || line[1] === '\t')
		? line.slice(1)
		: line;

export const applyMotdAlignmentEscape = (line: string) => (/^[ \t]/.test(line) ? `\\${line}` : line);

export const MOTD_COLOR_OPTIONS = [
	{ label: 'Black', legacyCode: '0', miniMessageTag: 'black', hex: '#000000' },
	{ label: 'Dark blue', legacyCode: '1', miniMessageTag: 'dark_blue', hex: '#0000aa' },
	{ label: 'Dark green', legacyCode: '2', miniMessageTag: 'dark_green', hex: '#00aa00' },
	{ label: 'Dark aqua', legacyCode: '3', miniMessageTag: 'dark_aqua', hex: '#00aaaa' },
	{ label: 'Dark red', legacyCode: '4', miniMessageTag: 'dark_red', hex: '#aa0000' },
	{ label: 'Dark purple', legacyCode: '5', miniMessageTag: 'dark_purple', hex: '#aa00aa' },
	{ label: 'Gold', legacyCode: '6', miniMessageTag: 'gold', hex: '#ffaa00' },
	{ label: 'Gray', legacyCode: '7', miniMessageTag: 'gray', hex: '#aaaaaa' },
	{ label: 'Dark gray', legacyCode: '8', miniMessageTag: 'dark_gray', hex: '#555555' },
	{ label: 'Blue', legacyCode: '9', miniMessageTag: 'blue', hex: '#5555ff' },
	{ label: 'Green', legacyCode: 'a', miniMessageTag: 'green', hex: '#55ff55' },
	{ label: 'Aqua', legacyCode: 'b', miniMessageTag: 'aqua', hex: '#55ffff' },
	{ label: 'Red', legacyCode: 'c', miniMessageTag: 'red', hex: '#ff5555' },
	{ label: 'Light purple', legacyCode: 'd', miniMessageTag: 'light_purple', hex: '#ff55ff' },
	{ label: 'Yellow', legacyCode: 'e', miniMessageTag: 'yellow', hex: '#ffff55' },
	{ label: 'White', legacyCode: 'f', miniMessageTag: 'white', hex: '#ffffff' },
] as const;

export const MOTD_DECORATION_OPTIONS = [
	{ label: 'Bold', legacyCode: 'l', miniMessageTag: 'bold', key: 'bold' as const },
	{ label: 'Italic', legacyCode: 'o', miniMessageTag: 'italic', key: 'italic' as const },
	{ label: 'Underline', legacyCode: 'n', miniMessageTag: 'underlined', key: 'underlined' as const },
	{
		label: 'Strikethrough',
		legacyCode: 'm',
		miniMessageTag: 'strikethrough',
		key: 'strikethrough' as const,
	},
	{ label: 'Obfuscated', legacyCode: 'k', miniMessageTag: 'obfuscated', key: 'obfuscated' as const },
] as const;

type RgbColor = { r: number; g: number; b: number };

const LEGACY_COLOR_CODES: Record<string, string> = Object.fromEntries(
	MOTD_COLOR_OPTIONS.map((option) => [option.legacyCode, option.hex]),
);

const DECORATION_CODES: Record<string, MotdDecorationKey> = {
	l: 'bold',
	o: 'italic',
	n: 'underlined',
	m: 'strikethrough',
	k: 'obfuscated',
};

const MINI_MESSAGE_COLOR_CODES: Record<string, string> = {
	...Object.fromEntries(MOTD_COLOR_OPTIONS.map((option) => [option.miniMessageTag, option.hex])),
	// MiniMessage also accepts the British spellings.
	dark_grey: '#555555',
	grey: '#aaaaaa',
};

const MINI_MESSAGE_COLOR_ALIASES = new Set(Object.keys(MINI_MESSAGE_COLOR_CODES));

const normalizeLineBreaks = (value: string) => value.replace(/\r\n?/g, '\n');

const cloneStyle = (style: MotdPreviewStyle): MotdPreviewStyle => ({ ...style });

export const baseMotdStyle = (): MotdPreviewStyle => ({
	color: undefined,
	colorToken: undefined,
	shadowColor: undefined,
	shadowToken: undefined,
	bold: false,
	italic: false,
	underlined: false,
	strikethrough: false,
	obfuscated: false,
});

export const hexToRgb = (value: string): RgbColor | null => {
	const normalized = value.trim().replace(/^#/, '');
	if (!/^[0-9a-f]{6}(?:[0-9a-f]{2})?$/i.test(normalized)) {
		return null;
	}

	return {
		r: Number.parseInt(normalized.slice(0, 2), 16),
		g: Number.parseInt(normalized.slice(2, 4), 16),
		b: Number.parseInt(normalized.slice(4, 6), 16),
	};
};

const rgbaToCss = (value: RgbColor, alpha: number) => `rgba(${value.r}, ${value.g}, ${value.b}, ${alpha})`;

const resolveShadowColor = (value: string | undefined, alpha = 0.25): string | undefined => {
	if (!value) return undefined;
	const normalized = value.trim().toLowerCase();
	if (!normalized) return undefined;

	if (normalized.startsWith('#')) {
		const hex = normalized.replace(/^#/, '');
		if (/^[0-9a-f]{8}$/i.test(hex)) {
			const rgb = hexToRgb(hex.slice(0, 6));
			const parsedAlpha = Number.parseInt(hex.slice(6, 8), 16) / 255;
			return rgb ? rgbaToCss(rgb, parsedAlpha) : undefined;
		}

		const rgb = hexToRgb(hex);
		return rgb ? rgbaToCss(rgb, alpha) : undefined;
	}

	const rgb = hexToRgb(MINI_MESSAGE_COLOR_CODES[normalized] ?? LEGACY_COLOR_CODES[normalized] ?? '');
	return rgb ? rgbaToCss(rgb, alpha) : undefined;
};

const normalizeColorToken = (value: string | undefined): string | undefined => {
	if (!value) return undefined;
	const trimmed = value.trim();
	if (!trimmed) return undefined;
	if (trimmed.startsWith('#')) {
		const normalized = trimmed.length === 7 || trimmed.length === 9 ? trimmed : undefined;
		return normalized?.toLowerCase();
	}

	const named = MINI_MESSAGE_COLOR_CODES[trimmed.toLowerCase()] ?? LEGACY_COLOR_CODES[trimmed.toLowerCase()];
	return named?.toLowerCase();
};

type MiniMessageFrame = { kind: string; style: MotdPreviewStyle; effect?: MotdPreviewEffect };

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

// server.properties may be read as ISO-8859-1, so everything outside printable
// ASCII is stored as a `\uXXXX` escape: `§` and accented letters alike (mserve
// writes a new server's name the same way).
const PROPERTIES_UNICODE_ESCAPE = /\\u([0-9a-fA-F]{4})/g;

const decodeLegacyMotdText = (value: string) =>
	normalizeLineBreaks(value).replace(PROPERTIES_UNICODE_ESCAPE, (_, hex: string) =>
		String.fromCharCode(Number.parseInt(hex, 16)),
	);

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

const clampMotdLines = (value: string, maxLines = MOTD_MAX_LINES) =>
	normalizeLineBreaks(value).split('\n').slice(0, maxLines).join('\n');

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
	const withNewlines = decodeLegacyMotdText(value)
		.replace(/\\n/g, '\n')
		.replace(LINE_BREAK_RESET, '\n');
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
	const [firstLine = '', ...rest] = clampMotdLines(normalizeLineBreaks(value)).split('\n');
	return [stripMotdAlignmentEscape(firstLine), ...rest].join('\n');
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

			if (lower === 'reset') {
				flush();
				stack.splice(1);
				stack[0] = { kind: 'base', style: baseMotdStyle() };
				index = closeIndex;
				continue;
			}

			if (lower === 'newline' || lower === 'br') {
				buffer += '\n';
				index = closeIndex;
				continue;
			}

			if (lower.startsWith('/')) {
				flush();
				closeMiniMessageFrame(stack, lower.slice(1).split(':')[0].trim());
				index = closeIndex;
				continue;
			}

			const parsed = parseMiniMessageOpeningTag(rawTag);
			if (parsed) {
				flush();
				if (parsed.kind === 'effect') {
					stack.push({
						kind: 'effect',
						style: cloneStyle(stack[stack.length - 1].style),
						effect: parsed.effect,
					});
				} else {
					stack.push({
						kind: parsed.kind,
						style: { ...stack[stack.length - 1].style, ...parsed.style },
					});
				}
				index = closeIndex;
				continue;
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
		format === 'minimessage' ? normalized.replace(/<\s*(?:newline|br)\s*>/gi, '\n') : normalized;
	const lines = clampMotdLines(previewValue).split('\n');

	if (format === 'minimessage') {
		const stack: MiniMessageFrame[] = [{ kind: 'base', style: baseMotdStyle() }];
		return lines.map((line) => parseMiniMessagePreviewLine(line, stack));
	}

	// The first line's alignment backslash is an escape, not visible content.
	return lines.map((line, index) =>
		parseLegacyPreviewLine(index === 0 ? stripMotdAlignmentEscape(line) : line),
	);
};

export const applyMotdAlignment = (value: string, format: MotdFormat, alignment: MotdAlignment) => {
	const trimmedLines = clampMotdLines(value)
		.split('\n')
		.map((line, index) =>
			(format === 'legacy' && index === 0 ? stripMotdAlignmentEscape(line) : line).replace(/^[ \t]+/, ''),
		);
	// Parsed together because line 2 can inherit bold from line 1. The space in
	// front of each line shows how wide its padding spaces will be.
	const previewLines = parseMotdPreviewLines(trimmedLines.map((line) => ` ${line}`).join('\n'), format);

	return trimmedLines
		.map((trimmedLine, index) => {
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
		})
		.join('\n');
};
