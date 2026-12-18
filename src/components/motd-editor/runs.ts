/** Styled text runs: the model the MOTD editor edits. */

import {
	baseMotdStyle,
	measureMotdRunsWidth,
	measureMotdWidth,
	motdCharAdvance,
	MOTD_LINE_PIXEL_BUDGET,
	MOTD_MAX_LINES,
	type MotdPreviewEffect,
	type MotdPreviewRun,
	type MotdPreviewStyle,
} from '@/lib/motd-format';

export type MotdEditorSelection = {
	startLine: number;
	startOffset: number;
	endLine: number;
	endOffset: number;
};

export type MotdRichLine = MotdPreviewRun[];

export const normalizeStyle = (style?: MotdPreviewStyle): MotdPreviewStyle => ({
	...baseMotdStyle(),
	...style,
	bold: Boolean(style?.bold),
	italic: Boolean(style?.italic),
	underlined: Boolean(style?.underlined),
	strikethrough: Boolean(style?.strikethrough),
	obfuscated: Boolean(style?.obfuscated),
});

export const cloneRun = (run: MotdPreviewRun): MotdPreviewRun => ({
	text: run.text,
	style: normalizeStyle(run.style),
	effect: run.effect ? { ...run.effect } : undefined,
});

const areEffectsEqual = (left?: MotdPreviewEffect, right?: MotdPreviewEffect) =>
	JSON.stringify(left ?? null) === JSON.stringify(right ?? null);

export const areStylesEqual = (left?: MotdPreviewStyle, right?: MotdPreviewStyle) => {
	const normalizedLeft = normalizeStyle(left);
	const normalizedRight = normalizeStyle(right);

	return (
		normalizedLeft.color === normalizedRight.color &&
		normalizedLeft.colorToken === normalizedRight.colorToken &&
		normalizedLeft.shadowColor === normalizedRight.shadowColor &&
		normalizedLeft.shadowToken === normalizedRight.shadowToken &&
		normalizedLeft.bold === normalizedRight.bold &&
		normalizedLeft.italic === normalizedRight.italic &&
		normalizedLeft.underlined === normalizedRight.underlined &&
		normalizedLeft.strikethrough === normalizedRight.strikethrough &&
		normalizedLeft.obfuscated === normalizedRight.obfuscated
	);
};

const areRunsVisuallyEqual = (left: MotdPreviewRun, right: MotdPreviewRun) =>
	areStylesEqual(left.style, right.style) && areEffectsEqual(left.effect, right.effect);

export const appendRun = (runs: MotdPreviewRun[], run: MotdPreviewRun) => {
	const text = run.text.replace(/\u00a0/g, ' ').replace(/\r?\n/g, '');
	if (!text) return;

	const normalizedRun = {
		text,
		style: normalizeStyle(run.style),
		effect: run.effect ? { ...run.effect } : undefined,
	};
	const previous = runs[runs.length - 1];

	if (previous && areRunsVisuallyEqual(previous, normalizedRun)) {
		previous.text += normalizedRun.text;
		return;
	}

	runs.push(normalizedRun);
};

export const mergeRuns = (runs: MotdPreviewRun[]) =>
	runs.reduce<MotdPreviewRun[]>((nextRuns, run) => {
		appendRun(nextRuns, run);
		return nextRuns;
	}, []);

// Character count — used for caret/selection offsets, which are per-character.
export const getRunsLength = (runs: MotdPreviewRun[]) => runs.reduce((total, run) => total + run.text.length, 0);

export const lineHasBold = (runs: MotdPreviewRun[]) => runs.some((run) => Boolean(run.style.bold));

// Slice text so its rendered pixel width does not exceed `remaining`, allowing the
// final glyph to tip over the budget (matching how Minecraft fits the last char).
export const sliceTextToBudget = (text: string, bold: boolean, remaining: number) => {
	let used = 0;
	let output = '';
	for (const char of text) {
		if (used >= remaining) break;
		output += char;
		used += motdCharAdvance(char, bold);
	}
	return output;
};

export const clampRunsToWidth = (runs: MotdPreviewRun[]) => {
	let used = 0;
	const nextRuns: MotdPreviewRun[] = [];

	for (const run of runs) {
		if (used >= MOTD_LINE_PIXEL_BUDGET) break;

		const bold = Boolean(run.style.bold);
		const text = sliceTextToBudget(run.text, bold, MOTD_LINE_PIXEL_BUDGET - used);
		appendRun(nextRuns, { ...cloneRun(run), text });
		used += measureMotdWidth(text, bold);
	}

	return nextRuns;
};

export const isBaseStyle = (style?: MotdPreviewStyle) => {
	const normalized = normalizeStyle(style);
	return (
		!normalized.color &&
		!normalized.shadowColor &&
		!normalized.bold &&
		!normalized.italic &&
		!normalized.underlined &&
		!normalized.strikethrough &&
		!normalized.obfuscated
	);
};

export const normalizeSelection = (selection: MotdEditorSelection): MotdEditorSelection => {
	const startsAfterEnd =
		selection.startLine > selection.endLine ||
		(selection.startLine === selection.endLine && selection.startOffset > selection.endOffset);

	if (!startsAfterEnd) return selection;

	return {
		startLine: selection.endLine,
		startOffset: selection.endOffset,
		endLine: selection.startLine,
		endOffset: selection.startOffset,
	};
};

export const isSelectionCollapsed = (selection: MotdEditorSelection) =>
	selection.startLine === selection.endLine && selection.startOffset === selection.endOffset;

export const sliceRuns = (runs: MotdPreviewRun[], startOffset: number, endOffset: number) => {
	const slicedRuns: MotdPreviewRun[] = [];
	let cursor = 0;

	for (const run of runs) {
		const runStart = cursor;
		const runEnd = cursor + run.text.length;
		cursor = runEnd;

		if (runEnd <= startOffset || runStart >= endOffset) continue;

		const textStart = Math.max(0, startOffset - runStart);
		const textEnd = Math.min(run.text.length, endOffset - runStart);
		appendRun(slicedRuns, {
			...cloneRun(run),
			text: run.text.slice(textStart, textEnd),
		});
	}

	return slicedRuns;
};

export const replaceRunsInRange = (
	runs: MotdPreviewRun[],
	startOffset: number,
	endOffset: number,
	insertedRuns: MotdPreviewRun[],
) =>
	mergeRuns([
		...sliceRuns(runs, 0, startOffset),
		...insertedRuns.map(cloneRun),
		...sliceRuns(runs, endOffset, getRunsLength(runs)),
	]);

// Pixel budget left for inserting into a line once the runs that survive the
// replacement (everything outside [startOffset, endOffset)) are accounted for.
export const availableInsertWidth = (line: MotdPreviewRun[], startOffset: number, endOffset: number) => {
	const keptWidth =
		measureMotdRunsWidth(sliceRuns(line, 0, startOffset)) +
		measureMotdRunsWidth(sliceRuns(line, endOffset, getRunsLength(line)));
	return Math.max(0, MOTD_LINE_PIXEL_BUDGET - keptWidth);
};

export const clampSelectionToLines = (
	selection: MotdEditorSelection,
	lines: MotdRichLine[],
): MotdEditorSelection => {
	const startLine = Math.min(MOTD_MAX_LINES - 1, Math.max(0, selection.startLine));
	const endLine = Math.min(MOTD_MAX_LINES - 1, Math.max(0, selection.endLine));

	return {
		startLine,
		startOffset: Math.min(selection.startOffset, getRunsLength(lines[startLine] ?? [])),
		endLine,
		endOffset: Math.min(selection.endOffset, getRunsLength(lines[endLine] ?? [])),
	};
};

export const getSelectedRuns = (lines: MotdRichLine[], selection: MotdEditorSelection) => {
	const normalizedSelection = normalizeSelection(selection);
	const runs: MotdPreviewRun[] = [];

	for (
		let lineIndex = normalizedSelection.startLine;
		lineIndex <= normalizedSelection.endLine;
		lineIndex += 1
	) {
		const line = lines[lineIndex] ?? [];
		const startOffset = lineIndex === normalizedSelection.startLine ? normalizedSelection.startOffset : 0;
		const endOffset =
			lineIndex === normalizedSelection.endLine ? normalizedSelection.endOffset : getRunsLength(line);
		runs.push(...sliceRuns(line, startOffset, endOffset));
	}

	return runs;
};

export const transformSelectedRuns = (
	lines: MotdRichLine[],
	selection: MotdEditorSelection,
	transform: (run: MotdPreviewRun) => MotdPreviewRun,
) => {
	const nextLines = lines.map((line) => line.map(cloneRun));
	const normalizedSelection = normalizeSelection(selection);

	for (
		let lineIndex = normalizedSelection.startLine;
		lineIndex <= normalizedSelection.endLine;
		lineIndex += 1
	) {
		const line = nextLines[lineIndex] ?? [];
		const startOffset = lineIndex === normalizedSelection.startLine ? normalizedSelection.startOffset : 0;
		const endOffset =
			lineIndex === normalizedSelection.endLine ? normalizedSelection.endOffset : getRunsLength(line);

		const selectedRuns = sliceRuns(line, startOffset, endOffset).map(transform);
		nextLines[lineIndex] = replaceRunsInRange(line, startOffset, endOffset, selectedRuns);
	}

	return nextLines;
};

export const createStyledInsertionRuns = (text: string, style: MotdPreviewStyle) =>
	text.replace(/\r?\n/g, '')
		? [
				{
					text: text.replace(/\r?\n/g, ''),
					style: normalizeStyle(style),
				},
			]
		: [];
