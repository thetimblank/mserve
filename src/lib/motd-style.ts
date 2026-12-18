/** MOTD styles, colors, line limits and text clean-up. */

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
export const MOTD_LINE_PIXEL_BUDGET = MOTD_VISUAL_LINE_WIDTH * MOTD_CHAR_ADVANCE;

 // 264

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

export const LEGACY_COLOR_CODES: Record<string, string> = Object.fromEntries(
	MOTD_COLOR_OPTIONS.map((option) => [option.legacyCode, option.hex]),
);

export const DECORATION_CODES: Record<string, MotdDecorationKey> = {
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

export const MINI_MESSAGE_COLOR_ALIASES = new Set(Object.keys(MINI_MESSAGE_COLOR_CODES));

export const normalizeLineBreaks = (value: string) => value.replace(/\r\n?/g, '\n');

export const cloneStyle = (style: MotdPreviewStyle): MotdPreviewStyle => ({ ...style });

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

export const resolveShadowColor = (value: string | undefined, alpha = 0.25): string | undefined => {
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

export const normalizeColorToken = (value: string | undefined): string | undefined => {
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

// server.properties may be read as ISO-8859-1, so everything outside printable
// ASCII is stored as a `\uXXXX` escape: `§` and accented letters alike (mserve
// writes a new server's name the same way).
const PROPERTIES_UNICODE_ESCAPE = /\\u([0-9a-fA-F]{4})/g;

export const decodeLegacyMotdText = (value: string) =>
	normalizeLineBreaks(value).replace(PROPERTIES_UNICODE_ESCAPE, (_, hex: string) =>
		String.fromCharCode(Number.parseInt(hex, 16)),
	);

export const clampMotdLines = (value: string, maxLines = MOTD_MAX_LINES) =>
	normalizeLineBreaks(value).split('\n').slice(0, maxLines).join('\n');
