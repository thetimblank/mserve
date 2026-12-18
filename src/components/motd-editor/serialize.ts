/** Turns runs into legacy or MiniMessage text and back. */

import {
	applyMotdAlignmentEscape,
	MOTD_COLOR_OPTIONS,
	MOTD_DECORATION_OPTIONS,
	MOTD_MAX_LINES,
	parseMotdPreviewLines,
	type MotdFormat,
	type MotdPreviewRun,
	type MotdPreviewStyle,
} from '@/lib/motd-format';
import {
	areStylesEqual,
	clampRunsToWidth,
	cloneRun,
	getRunsLength,
	isBaseStyle,
	mergeRuns,
	type MotdRichLine,
	normalizeStyle,
} from './runs';

export const SECTION_SIGN = '\u00a7';

export const getEditorLinesFromValue = (value: string, format: MotdFormat): MotdRichLine[] => {
	const parsedLines = parseMotdPreviewLines(value, format).slice(0, MOTD_MAX_LINES);
	const lines = Array.from({ length: MOTD_MAX_LINES }, (_, index) =>
		clampRunsToWidth((parsedLines[index] ?? []).map(cloneRun)),
	);

	return lines;
};

const getLegacyColorCode = (style: MotdPreviewStyle) =>
	MOTD_COLOR_OPTIONS.find((option) => option.hex.toLowerCase() === style.color?.toLowerCase())?.legacyCode;

const serializeLegacyRuns = (runs: MotdPreviewRun[]) => {
	let output = '';
	let previousStyle = normalizeStyle();

	for (const run of mergeRuns(runs)) {
		const style = normalizeStyle(run.style);

		if (!areStylesEqual(style, previousStyle)) {
			if (isBaseStyle(style)) {
				output += `${SECTION_SIGN}r`;
			} else {
				if (!isBaseStyle(previousStyle)) {
					output += `${SECTION_SIGN}r`;
				}

				const colorCode = getLegacyColorCode(style);
				if (colorCode) {
					output += `${SECTION_SIGN}${colorCode}`;
				}

				for (const option of MOTD_DECORATION_OPTIONS) {
					if (style[option.key]) {
						output += `${SECTION_SIGN}${option.legacyCode}`;
					}
				}
			}
		}

		output += run.text;
		previousStyle = style;
	}

	return output;
};

const escapeMiniMessageText = (value: string) => value.replace(/\\/g, '\\\\').replace(/</g, '\\<');

const getMiniMessageColorTag = (style: MotdPreviewStyle) => {
	const token = style.colorToken?.trim();
	if (token) return token;

	const matchingOption = MOTD_COLOR_OPTIONS.find(
		(option) => option.hex.toLowerCase() === style.color?.toLowerCase(),
	);
	return matchingOption?.miniMessageTag ?? style.color;
};

const serializeMiniMessageRuns = (runs: MotdPreviewRun[]) =>
	mergeRuns(runs)
		.map((run) => {
			const style = normalizeStyle(run.style);
			const tags: string[] = [];

			if (run.effect?.tag) {
				tags.push(run.effect.tag);
			}

			const colorTag = getMiniMessageColorTag(style);
			if (colorTag) {
				tags.push(colorTag);
			}

			if (style.shadowToken) {
				tags.push(`shadow:${style.shadowToken}`);
			}

			for (const option of MOTD_DECORATION_OPTIONS) {
				if (style[option.key]) {
					tags.push(option.miniMessageTag);
				}
			}

			const openingTags = tags.map((tag) => `<${tag}>`).join('');
			return `${openingTags}${escapeMiniMessageText(run.text)}${tags.length > 0 ? '<reset>' : ''}`;
		})
		.join('');

const serializeRuns = (runs: MotdPreviewRun[], format: MotdFormat) =>
	format === 'legacy' ? serializeLegacyRuns(runs) : serializeMiniMessageRuns(runs);

export const serializeLines = (lines: MotdRichLine[], format: MotdFormat) => {
	const clampedLines = Array.from({ length: MOTD_MAX_LINES }, (_, index) =>
		clampRunsToWidth(lines[index] ?? []),
	);
	const serializedLines = clampedLines.map((line, index) => {
		const serialized = serializeRuns(line, format);
		// Re-attach the leading alignment backslash the visual editor hides, so the
		// first line's leading spaces survive back into server.properties.
		return format === 'legacy' && index === 0 ? applyMotdAlignmentEscape(serialized) : serialized;
	});

	return getRunsLength(clampedLines[1]) > 0 ? serializedLines.join('\n') : serializedLines[0];
};
