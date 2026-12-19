/** Renders runs into the contenteditable lines, and reads runs and the selection back out. */

import * as React from 'react';
import {
	hexToRgb,
	type MotdPreviewEffect,
	type MotdPreviewRun,
	type MotdPreviewStyle,
} from '@/lib/motd-format';
import {
	appendRun,
	clampRunsToWidth,
	cloneRun,
	getRunsLength,
	type MotdEditorSelection,
	normalizeSelection,
	normalizeStyle,
} from './runs';

/** CSS pixels per game pixel. The editor draws the server list at GUI scale 2. */
const MOTD_PIXEL = 2;
// At 16px this font advances 9.6px per glyph and 6.4px per space, while vanilla advances
// 12px and 8px (6 and 4 game pixels). Letters get 2.4px extra; a space then lands at 8.8px,
// so it pulls back 0.8px. Bold glyphs advance one game pixel (2px) more.
export const MOTD_LETTER_SPACING = '2.4px';
export const MOTD_WORD_SPACING = '-0.8px';
const MOTD_BOLD_LETTER_SPACING = '4.4px';

const getDecorationLine = (style: MotdPreviewStyle) =>
	[style.underlined ? 'underline' : null, style.strikethrough ? 'line-through' : null]
		.filter(Boolean)
		.join(' ');

const buildTextShadow = (style: MotdPreviewStyle, textColor: string) => {
	const parts: string[] = [];

	// Minecraft renders bold by drawing each glyph a second time one game pixel to the
	// right (not with a heavier font weight). Emulating that with a text-shadow keeps the
	// thickening on the correct side instead of the faux-bold down-and-left smear. The
	// editor draws at GUI scale 2, so a game pixel is 2px.
	if (style.bold) {
		parts.push(`${MOTD_PIXEL}px 0 0 ${textColor}`);
	}

	if (style.shadowColor) {
		parts.push(`0 0 0.15em ${style.shadowColor}`, `0.05em 0.05em 0 ${style.shadowColor}`);
	}

	return parts.length > 0 ? parts.join(', ') : undefined;
};

const toEditorCss = (run: MotdPreviewRun, colorOverride?: string): React.CSSProperties => {
	const style = normalizeStyle(run.style);
	const decorationLine = getDecorationLine(style);
	const color = colorOverride ?? style.color;

	return {
		color,
		fontWeight: 400,
		fontStyle: style.italic ? 'italic' : 'normal',
		textDecorationLine: decorationLine || undefined,
		textShadow: buildTextShadow(style, color ?? 'currentColor'),
		letterSpacing: style.bold ? MOTD_BOLD_LETTER_SPACING : undefined,
		whiteSpace: 'pre-wrap',
	};
};

const rgbToCss = (color: { r: number; g: number; b: number }) => `rgb(${color.r} ${color.g} ${color.b})`;

const mixRgb = (
	left: { r: number; g: number; b: number },
	right: { r: number; g: number; b: number },
	t: number,
) => ({
	r: Math.round(left.r + (right.r - left.r) * t),
	g: Math.round(left.g + (right.g - left.g) * t),
	b: Math.round(left.b + (right.b - left.b) * t),
});

const resolveEffectColor = (effect: MotdPreviewEffect, index: number, total: number) => {
	const progress = total <= 1 ? 0 : index / (total - 1);
	const shiftedProgress = (((progress + effect.phase) % 1) + 1) % 1;

	if (effect.type === 'rainbow') {
		const hue = Math.round(shiftedProgress * 360);
		return `hsl(${hue} 90% 60%)`;
	}

	const colors = effect.colors.length > 0 ? effect.colors : ['#ffffff'];
	if (colors.length === 1) {
		return colors[0];
	}

	const scaled = shiftedProgress * (colors.length - 1);
	const leftIndex = Math.min(colors.length - 1, Math.max(0, Math.floor(scaled)));
	const rightIndex = Math.min(colors.length - 1, leftIndex + 1);
	const localProgress = scaled - leftIndex;
	const left = hexToRgb(colors[leftIndex]) ?? { r: 255, g: 255, b: 255 };
	const right = hexToRgb(colors[rightIndex]) ?? left;
	return rgbToCss(mixRgb(left, right, effect.reverse ? 1 - localProgress : localProgress));
};

const stylePayload = (run: MotdPreviewRun) =>
	JSON.stringify({
		style: normalizeStyle(run.style),
		effect: run.effect,
	});

const parseStylePayload = (value: string | null): MotdPreviewRun => {
	if (!value) {
		return { text: '', style: normalizeStyle() };
	}

	try {
		const parsed = JSON.parse(value) as {
			style?: MotdPreviewStyle;
			effect?: MotdPreviewEffect;
		};

		return {
			text: '',
			style: normalizeStyle(parsed.style),
			effect: parsed.effect,
		};
	} catch {
		return { text: '', style: normalizeStyle() };
	}
};

const readElementStyle = (element: Element, inheritedRun: MotdPreviewRun): MotdPreviewRun => {
	const payload = parseStylePayload(element.getAttribute('data-motd-style'));
	if (element.hasAttribute('data-motd-style')) {
		return payload;
	}

	const nextRun = cloneRun(inheritedRun);
	const tagName = element.tagName.toLowerCase();

	if (tagName === 'b' || tagName === 'strong') {
		nextRun.style.bold = true;
	}

	if (tagName === 'i' || tagName === 'em') {
		nextRun.style.italic = true;
	}

	if (tagName === 'u') {
		nextRun.style.underlined = true;
	}

	if (tagName === 's' || tagName === 'strike' || tagName === 'del') {
		nextRun.style.strikethrough = true;
	}

	return nextRun;
};

export const readLineRunsFromElement = (element: HTMLElement | null): MotdPreviewRun[] => {
	if (!element) return [];

	const runs: MotdPreviewRun[] = [];

	const walk = (node: Node, inheritedRun: MotdPreviewRun) => {
		if (node.nodeType === Node.TEXT_NODE) {
			appendRun(runs, {
				...cloneRun(inheritedRun),
				text: node.textContent ?? '',
			});
			return;
		}

		if (node.nodeType !== Node.ELEMENT_NODE) return;

		const elementNode = node as Element;
		if (elementNode.tagName.toLowerCase() === 'br') return;

		const nextRun = readElementStyle(elementNode, inheritedRun);
		elementNode.childNodes.forEach((childNode) => walk(childNode, nextRun));
	};

	element.childNodes.forEach((childNode) => walk(childNode, { text: '', style: normalizeStyle() }));
	return clampRunsToWidth(runs);
};

const getLineElementForNode = (node: Node | null): HTMLElement | null => {
	if (!node) return null;

	const element = node.nodeType === Node.ELEMENT_NODE ? (node as Element) : node.parentElement;
	return element?.closest<HTMLElement>('[data-motd-line]') ?? null;
};

const getLineIndex = (element: HTMLElement | null) => {
	const value = element?.dataset.motdLine;
	if (value === undefined) return -1;

	const index = Number.parseInt(value, 10);
	return Number.isFinite(index) ? index : -1;
};

const getOffsetWithinLine = (lineElement: HTMLElement, node: Node, offset: number) => {
	const range = document.createRange();
	range.selectNodeContents(lineElement);

	try {
		range.setEnd(node, offset);
		return range.toString().length;
	} catch {
		return getRunsLength(readLineRunsFromElement(lineElement));
	} finally {
		range.detach();
	}
};

export const readEditorSelection = (): MotdEditorSelection | null => {
	const selection = document.getSelection();
	if (!selection || selection.rangeCount === 0) return null;

	const anchorLine = getLineElementForNode(selection.anchorNode);
	const focusLine = getLineElementForNode(selection.focusNode);
	const anchorLineIndex = getLineIndex(anchorLine);
	const focusLineIndex = getLineIndex(focusLine);

	if (!anchorLine || !focusLine || anchorLineIndex < 0 || focusLineIndex < 0) {
		return null;
	}

	return normalizeSelection({
		startLine: anchorLineIndex,
		startOffset: getOffsetWithinLine(anchorLine, selection.anchorNode as Node, selection.anchorOffset),
		endLine: focusLineIndex,
		endOffset: getOffsetWithinLine(focusLine, selection.focusNode as Node, selection.focusOffset),
	});
};

export const findTextPosition = (
	lineElement: HTMLElement,
	offset: number,
): { node: Node; offset: number } => {
	const walker = document.createTreeWalker(lineElement, NodeFilter.SHOW_TEXT);
	let remaining = Math.max(0, offset);
	let lastTextNode: Text | null = null;

	while (walker.nextNode()) {
		const textNode = walker.currentNode as Text;
		const length = textNode.textContent?.length ?? 0;
		lastTextNode = textNode;

		if (remaining <= length) {
			return { node: textNode, offset: remaining };
		}

		remaining -= length;
	}

	if (lastTextNode) {
		return { node: lastTextNode, offset: lastTextNode.textContent?.length ?? 0 };
	}

	return { node: lineElement, offset: 0 };
};

const applyEditorCss = (element: HTMLElement, run: MotdPreviewRun, colorOverride?: string) => {
	const style = toEditorCss(run, colorOverride);
	element.style.color = typeof style.color === 'string' ? style.color : '';
	element.style.fontWeight = style.fontWeight ? String(style.fontWeight) : '';
	element.style.fontStyle = typeof style.fontStyle === 'string' ? style.fontStyle : '';
	element.style.textDecorationLine =
		typeof style.textDecorationLine === 'string' ? style.textDecorationLine : '';
	element.style.textShadow = typeof style.textShadow === 'string' ? style.textShadow : '';
	element.style.letterSpacing = typeof style.letterSpacing === 'string' ? style.letterSpacing : '';
	element.style.whiteSpace = 'pre-wrap';
	element.classList.toggle('motd-obfuscated', Boolean(normalizeStyle(run.style).obfuscated));
};

const createRunSpan = (run: MotdPreviewRun, text: string, colorOverride?: string) => {
	const span = document.createElement('span');
	span.dataset.motdStyle = stylePayload(run);
	applyEditorCss(span, run, colorOverride);
	span.textContent = text;
	return span;
};

export const renderRunsIntoElement = (element: HTMLElement | null, runs: MotdPreviewRun[]) => {
	if (!element) return;

	const fragment = document.createDocumentFragment();

	for (const run of runs) {
		if (run.effect) {
			const characters = run.text.split('');

			characters.forEach((char, charIndex) => {
				const span = createRunSpan(
					run,
					char,
					resolveEffectColor(run.effect as MotdPreviewEffect, charIndex, characters.length),
				);
				span.style.display = 'inline-block';
				fragment.append(span);
			});
			continue;
		}

		fragment.append(createRunSpan(run, run.text));
	}

	element.replaceChildren(fragment);
};
