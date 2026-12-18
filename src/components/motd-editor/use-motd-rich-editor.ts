import * as React from 'react';
import {
	measureMotdRunsWidth,
	MOTD_LINE_PIXEL_BUDGET,
	MOTD_MAX_LINES,
	type MotdDecorationKey,
	type MotdFormat,
	type MotdPreviewRun,
	type MotdPreviewStyle,
} from '@/lib/motd-format';
import { findTextPosition, readEditorSelection, readLineRunsFromElement, renderRunsIntoElement } from './dom';
import {
	availableInsertWidth,
	clampRunsToWidth,
	clampSelectionToLines,
	cloneRun,
	createStyledInsertionRuns,
	getRunsLength,
	getSelectedRuns,
	isBaseStyle,
	isSelectionCollapsed,
	type MotdEditorSelection,
	type MotdRichLine,
	normalizeSelection,
	normalizeStyle,
	replaceRunsInRange,
	sliceRuns,
	sliceTextToBudget,
	transformSelectedRuns,
} from './runs';
import { serializeLines } from './serialize';

type Args = {
	richLines: MotdRichLine[];
	format: MotdFormat;
	onChange: (nextValue: string) => void;
	isLocked: boolean;
	/** The lines are plain inputs instead of contenteditable elements. */
	sourceMode: boolean;
};

/**
 * The visual editing side of the MOTD editor: the contenteditable lines, the
 * selection in them, and the style that applies to the next typed text.
 */
export const useMotdRichEditor = ({ richLines, format, onChange, isLocked, sourceMode }: Args) => {
	const lineRefs = React.useRef<Array<HTMLDivElement | null>>([]);
	const selectionRef = React.useRef<MotdEditorSelection | null>(null);
	const pendingSelectionRef = React.useRef<MotdEditorSelection | null>(null);
	const [activeLine, setActiveLine] = React.useState(0);
	const [pendingStyle, setPendingStyle] = React.useState<MotdPreviewStyle>(() => normalizeStyle());

	const readLinesFromDom = React.useCallback(
		() =>
			Array.from({ length: MOTD_MAX_LINES }, (_, index) =>
				readLineRunsFromElement(lineRefs.current[index]),
			),
		[],
	);

	const captureSelection = React.useCallback(() => {
		const selection = readEditorSelection();
		if (selection) {
			selectionRef.current = selection;
			setActiveLine(selection.endLine);
		}

		return selection;
	}, []);

	const restoreSelection = React.useCallback((selection: MotdEditorSelection) => {
		const normalizedSelection = normalizeSelection(selection);
		const startLine = lineRefs.current[normalizedSelection.startLine];
		const endLine = lineRefs.current[normalizedSelection.endLine];
		if (!startLine || !endLine) return;

		const startPosition = findTextPosition(startLine, normalizedSelection.startOffset);
		const endPosition = findTextPosition(endLine, normalizedSelection.endOffset);
		const range = document.createRange();
		range.setStart(startPosition.node, startPosition.offset);
		range.setEnd(endPosition.node, endPosition.offset);

		const browserSelection = document.getSelection();
		browserSelection?.removeAllRanges();
		browserSelection?.addRange(range);
		endLine.focus();
		selectionRef.current = normalizedSelection;
		setActiveLine(normalizedSelection.endLine);
	}, []);

	React.useLayoutEffect(() => {
		if (sourceMode) return;

		richLines.forEach((line, lineIndex) => {
			renderRunsIntoElement(lineRefs.current[lineIndex], line);
		});

		const selection = pendingSelectionRef.current;
		if (!selection) return;

		pendingSelectionRef.current = null;
		restoreSelection(clampSelectionToLines(selection, richLines));
	}, [restoreSelection, richLines, sourceMode]);

	React.useEffect(() => {
		if (sourceMode) return;

		const handleSelectionChange = () => {
			captureSelection();
		};

		document.addEventListener('selectionchange', handleSelectionChange);
		return () => document.removeEventListener('selectionchange', handleSelectionChange);
	}, [captureSelection, sourceMode]);

	const commitLines = React.useCallback(
		(lines: MotdRichLine[], selection?: MotdEditorSelection | null) => {
			const clampedLines = lines.map(clampRunsToWidth);
			const clampedSelection = selection ? clampSelectionToLines(selection, clampedLines) : null;
			clampedLines.forEach((line, lineIndex) => {
				renderRunsIntoElement(lineRefs.current[lineIndex], line);
			});
			if (clampedSelection) {
				restoreSelection(clampedSelection);
			}
			pendingSelectionRef.current = clampedSelection;
			onChange(serializeLines(clampedLines, format));
		},
		[format, onChange, restoreSelection],
	);

	const focusLine = React.useCallback(
		(lineIndex: number, offset: number) => {
			const lineLength = getRunsLength(readLineRunsFromElement(lineRefs.current[lineIndex]));
			const clampedOffset = Math.min(offset, lineLength);
			const selection = {
				startLine: lineIndex,
				startOffset: clampedOffset,
				endLine: lineIndex,
				endOffset: clampedOffset,
			};

			window.requestAnimationFrame(() => restoreSelection(selection));
		},
		[restoreSelection],
	);

	const handleRichInput = React.useCallback(() => {
		const selection = captureSelection();
		const nextLines = readLinesFromDom();
		commitLines(nextLines, selection);
	}, [captureSelection, commitLines, readLinesFromDom]);

	const insertTextAtSelection = React.useCallback(
		(text: string, style: MotdPreviewStyle = normalizeStyle()) => {
			if (isLocked || !text) return;

			const selection = captureSelection() ??
				selectionRef.current ?? {
					startLine: activeLine,
					startOffset: getRunsLength(readLineRunsFromElement(lineRefs.current[activeLine])),
					endLine: activeLine,
					endOffset: getRunsLength(readLineRunsFromElement(lineRefs.current[activeLine])),
				};
			const normalizedSelection = normalizeSelection(selection);
			const lines = readLinesFromDom();
			const textLines = text.replace(/\r\n?/g, '\n').split('\n');
			const firstText = textLines[0] ?? '';
			const secondText = textLines.slice(1).join(' ');
			const insertionStyle = normalizeStyle(style);

			if (!secondText || normalizedSelection.startLine === MOTD_MAX_LINES - 1) {
				const line = lines[normalizedSelection.startLine] ?? [];
				const available = availableInsertWidth(
					line,
					normalizedSelection.startOffset,
					normalizedSelection.endOffset,
				);
				const insertedText = sliceTextToBudget(firstText, Boolean(insertionStyle.bold), available);
				const insertedRuns = createStyledInsertionRuns(insertedText, insertionStyle);
				const nextLines = lines.map((entry) => entry.map(cloneRun));
				nextLines[normalizedSelection.startLine] = replaceRunsInRange(
					line,
					normalizedSelection.startOffset,
					normalizedSelection.endOffset,
					insertedRuns,
				);
				const nextOffset = normalizedSelection.startOffset + insertedText.length;
				commitLines(nextLines, {
					startLine: normalizedSelection.startLine,
					startOffset: nextOffset,
					endLine: normalizedSelection.startLine,
					endOffset: nextOffset,
				});
				return;
			}

			const firstLine = lines[normalizedSelection.startLine] ?? [];
			const secondLine = lines[normalizedSelection.startLine + 1] ?? [];
			const firstEnd =
				normalizedSelection.endLine === normalizedSelection.startLine
					? normalizedSelection.endOffset
					: getRunsLength(firstLine);
			const firstInserted = sliceTextToBudget(
				firstText,
				Boolean(insertionStyle.bold),
				availableInsertWidth(firstLine, normalizedSelection.startOffset, firstEnd),
			);
			const firstLineNext = replaceRunsInRange(
				firstLine,
				normalizedSelection.startOffset,
				firstEnd,
				createStyledInsertionRuns(firstInserted, insertionStyle),
			);
			const secondLineRemainder =
				normalizedSelection.endLine > normalizedSelection.startLine
					? sliceRuns(secondLine, normalizedSelection.endOffset, getRunsLength(secondLine))
					: secondLine;
			const secondInserted = sliceTextToBudget(
				secondText,
				Boolean(insertionStyle.bold),
				Math.max(0, MOTD_LINE_PIXEL_BUDGET - measureMotdRunsWidth(secondLineRemainder)),
			);
			const secondLineNext = clampRunsToWidth([
				...createStyledInsertionRuns(secondInserted, insertionStyle),
				...secondLineRemainder,
			]);
			const nextLines = lines.map((entry) => entry.map(cloneRun));
			nextLines[normalizedSelection.startLine] = firstLineNext;
			nextLines[normalizedSelection.startLine + 1] = secondLineNext;
			const nextOffset = Math.min(secondInserted.length, getRunsLength(secondLineNext));

			commitLines(nextLines, {
				startLine: normalizedSelection.startLine + 1,
				startOffset: nextOffset,
				endLine: normalizedSelection.startLine + 1,
				endOffset: nextOffset,
			});
		},
		[activeLine, captureSelection, commitLines, isLocked, readLinesFromDom],
	);

	const updateSelectedText = React.useCallback(
		(
			transform: (run: MotdPreviewRun) => MotdPreviewRun,
			fallbackStyle: (style: MotdPreviewStyle) => MotdPreviewStyle,
		) => {
			if (isLocked) return;

			const selection = captureSelection() ?? selectionRef.current;
			if (!selection || isSelectionCollapsed(selection)) {
				setPendingStyle((previous) => fallbackStyle(normalizeStyle(previous)));
				return;
			}

			const nextLines = transformSelectedRuns(readLinesFromDom(), selection, transform);
			commitLines(nextLines, selection);
		},
		[captureSelection, commitLines, isLocked, readLinesFromDom],
	);

	const applyColor = React.useCallback(
		(color: { color: string; colorToken: string }) => {
			updateSelectedText(
				(run) => ({
					...cloneRun(run),
					style: {
						...normalizeStyle(run.style),
						color: color.color,
						colorToken: color.colorToken,
					},
				}),
				(style) => ({
					...style,
					color: color.color,
					colorToken: color.colorToken,
				}),
			);
		},
		[updateSelectedText],
	);

	const applyShadow = React.useCallback(
		(hex: string) => {
			updateSelectedText(
				(run) => ({
					...cloneRun(run),
					style: {
						...normalizeStyle(run.style),
						shadowColor: hex,
						shadowToken: hex,
					},
				}),
				(style) => ({
					...style,
					shadowColor: hex,
					shadowToken: hex,
				}),
			);
		},
		[updateSelectedText],
	);

	const applyDecoration = React.useCallback(
		(key: MotdDecorationKey) => {
			const selection = captureSelection() ?? selectionRef.current;
			const lines = readLinesFromDom();
			const selectedRuns =
				selection && !isSelectionCollapsed(selection) ? getSelectedRuns(lines, selection) : [];
			const shouldEnable =
				selectedRuns.length === 0 || selectedRuns.some((run) => !normalizeStyle(run.style)[key]);

			updateSelectedText(
				(run) => ({
					...cloneRun(run),
					style: {
						...normalizeStyle(run.style),
						[key]: shouldEnable,
					},
				}),
				(style) => ({
					...style,
					[key]: !style[key],
				}),
			);
		},
		[captureSelection, readLinesFromDom, updateSelectedText],
	);

	const handleBeforeInput = React.useCallback(
		(event: React.FormEvent<HTMLDivElement>) => {
			const inputEvent = event.nativeEvent as InputEvent;

			if (inputEvent.inputType === 'insertParagraph' || inputEvent.inputType === 'insertLineBreak') {
				event.preventDefault();
				focusLine(Math.min(MOTD_MAX_LINES - 1, activeLine + 1), 0);
				return;
			}

			if (!inputEvent.data || !inputEvent.inputType.startsWith('insert')) return;

			const selection = captureSelection() ?? selectionRef.current;
			if (!selection || selection.startLine !== selection.endLine) return;

			const line = readLineRunsFromElement(lineRefs.current[selection.startLine]);
			const available = availableInsertWidth(line, selection.startOffset, selection.endOffset);
			const text = sliceTextToBudget(inputEvent.data, Boolean(pendingStyle.bold), available);

			if (available <= 0 || text.length < inputEvent.data.length || !isBaseStyle(pendingStyle)) {
				event.preventDefault();
				insertTextAtSelection(text, pendingStyle);
			}
		},
		[activeLine, captureSelection, focusLine, insertTextAtSelection, pendingStyle],
	);

	const handleLineKeyDown = React.useCallback(
		(event: React.KeyboardEvent<HTMLDivElement>, lineIndex: number) => {
			if (event.key === 'Enter') {
				event.preventDefault();
				focusLine(Math.min(MOTD_MAX_LINES - 1, lineIndex + 1), 0);
				return;
			}

			if (event.key === 'ArrowDown' && lineIndex < MOTD_MAX_LINES - 1) {
				const selection = captureSelection() ?? selectionRef.current;
				const offset = selection?.endOffset ?? 0;
				event.preventDefault();
				focusLine(lineIndex + 1, offset);
				return;
			}

			if (event.key === 'ArrowUp' && lineIndex > 0) {
				const selection = captureSelection() ?? selectionRef.current;
				const offset = selection?.endOffset ?? 0;
				event.preventDefault();
				focusLine(lineIndex - 1, offset);
				return;
			}

			if (event.key === 'Backspace' && lineIndex > 0) {
				const selection = captureSelection() ?? selectionRef.current;
				if (selection && isSelectionCollapsed(selection) && selection.startOffset === 0) {
					event.preventDefault();
					focusLine(
						lineIndex - 1,
						getRunsLength(readLineRunsFromElement(lineRefs.current[lineIndex - 1])),
					);
				}
			}
		},
		[captureSelection, focusLine],
	);

	const handlePaste = React.useCallback(
		(event: React.ClipboardEvent<HTMLDivElement>) => {
			event.preventDefault();
			insertTextAtSelection(event.clipboardData.getData('text/plain'), pendingStyle);
		},
		[insertTextAtSelection, pendingStyle],
	);

	return {
		lineRefs,
		activeLine,
		setActiveLine,
		pendingStyle,
		captureSelection,
		applyColor,
		applyShadow,
		applyDecoration,
		handleRichInput,
		handleBeforeInput,
		handleLineKeyDown,
		handlePaste,
	};
};
