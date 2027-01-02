import * as React from 'react';
import { Code, Type } from 'lucide-react';
import { SegmentedControl, type SegmentedControlOption } from '@/components/ui/segmented-control';
import { cn } from '@/lib/utils';
import {
	applyMotdAlignment,
	measureMotdRunsWidth,
	motdCharAdvance,
	MOTD_COLOR_OPTIONS,
	MOTD_DECORATION_OPTIONS,
	MOTD_VISUAL_LINE_WIDTH,
	MOTD_VISUAL_LINE_WIDTH_BOLD,
	type MotdAlignment,
	type MotdFormat,
} from '@/lib/motd-format';
import { MOTD_LETTER_SPACING, MOTD_WORD_SPACING } from './motd-editor/dom';
import { lineHasBold } from './motd-editor/runs';
import { getEditorLinesFromValue, SECTION_SIGN } from './motd-editor/serialize';
import { clampRawSourceValue } from './motd-editor/source-clamp';
import { MotdToolbar } from './motd-editor/motd-toolbar';
import { useMotdRichEditor } from './motd-editor/use-motd-rich-editor';

const EDIT_MODE_OPTIONS: SegmentedControlOption<'editor' | 'source'>[] = [
	{ value: 'editor', label: 'Editor', icon: Type },
	{ value: 'source', label: 'Source', icon: Code },
];

/** A line shows how many characters are left only once it gets this close to the limit. */
const REMAINING_HINT_THRESHOLD = 5;

type MotdEditorProps = {
	value: string;
	onChange: (nextValue: string) => void;
	format: MotdFormat;
	advancedMode?: boolean;
	disabled?: boolean;
	label: string;
	/** Rendered next to the label (a badge). */
	labelAddon?: React.ReactNode;
	description: React.ReactNode;
	/** Shown above the message in white, like the server name in the multiplayer list. */
	title?: React.ReactNode;
	/** Rendered left of the message, like the server icon in the multiplayer list. */
	icon?: React.ReactNode;
	className?: string;
};

const MotdEditor: React.FC<MotdEditorProps> = ({
	value,
	onChange,
	format,
	advancedMode = false,
	disabled = false,
	label,
	labelAddon,
	description,
	title,
	icon,
	className,
}) => {
	const sourceRefs = React.useRef<Array<HTMLInputElement | null>>([]);
	const [activeSourceLine, setActiveSourceLine] = React.useState(0);
	const [sourceMode, setSourceMode] = React.useState(false);

	React.useEffect(() => {
		if (!advancedMode) {
			setSourceMode(false);
		}
	}, [advancedMode]);

	const isLocked = disabled;
	const richLines = React.useMemo(() => getEditorLinesFromValue(value, format), [format, value]);
	const lineStats = React.useMemo(
		() =>
			richLines.map((line) => {
				const bold = lineHasBold(line);
				return {
					// Report length in "normal-character equivalents" so a bold line reads
					// out of 38 and a space-padded line counts spaces at their real width.
					used: Math.round(measureMotdRunsWidth(line) / motdCharAdvance('a', bold)),
					max: bold ? MOTD_VISUAL_LINE_WIDTH_BOLD : MOTD_VISUAL_LINE_WIDTH,
				};
			}),
		[richLines],
	);
	const sourceLines = React.useMemo(() => {
		const lines = value.replace(/\r\n?/g, '\n').split('\n');
		return [lines[0] ?? '', lines[1] ?? ''];
	}, [value]);

	const {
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
	} = useMotdRichEditor({ richLines, format, onChange, isLocked, sourceMode });

	const applyAlignment = React.useCallback(
		(alignment: MotdAlignment) => {
			if (isLocked) return;
			// Only the row being edited moves. No caret yet means the first row.
			const line = sourceMode ? activeSourceLine : activeLine;
			onChange(applyMotdAlignment(value, format, alignment, line, sourceMode));
		},
		[activeLine, activeSourceLine, format, isLocked, onChange, sourceMode, value],
	);

	const updateSourceLine = React.useCallback(
		(index: number, nextLine: string) => {
			if (isLocked) return;
			const lines = value.replace(/\r\n?/g, '\n').split('\n');
			const line0 = index === 0 ? nextLine : (lines[0] ?? '');
			const line1 = index === 1 ? nextLine : (lines[1] ?? '');
			const nextValue = line1.length > 0 ? `${line0}\n${line1}` : line0;
			onChange(clampRawSourceValue(nextValue, format));
		},
		[format, isLocked, onChange, value],
	);

	const insertSourceCode = React.useCallback(
		(code: string) => {
			if (isLocked) return;
			const index = activeSourceLine;
			const input = sourceRefs.current[index];
			const lineValue = value.replace(/\r\n?/g, '\n').split('\n')[index] ?? '';
			const start = input?.selectionStart ?? lineValue.length;
			const end = input?.selectionEnd ?? lineValue.length;
			updateSourceLine(index, `${lineValue.slice(0, start)}${code}${lineValue.slice(end)}`);

			const caret = start + code.length;
			window.requestAnimationFrame(() => {
				const target = sourceRefs.current[index];
				if (!target) return;
				target.focus();
				target.setSelectionRange(caret, caret);
			});
		},
		[activeSourceLine, isLocked, updateSourceLine, value],
	);

	// In source mode the toolbar inserts the raw code at the caret; in the visual
	// editor it restyles the current selection.
	const handleColorOption = React.useCallback(
		(option: (typeof MOTD_COLOR_OPTIONS)[number]) => {
			if (sourceMode) {
				insertSourceCode(
					format === 'legacy' ? `${SECTION_SIGN}${option.legacyCode}` : `<${option.miniMessageTag}>`,
				);
				return;
			}
			applyColor({
				color: option.hex,
				colorToken: format === 'legacy' ? option.legacyCode : option.miniMessageTag,
			});
		},
		[applyColor, format, insertSourceCode, sourceMode],
	);

	const handleDecorationOption = React.useCallback(
		(option: (typeof MOTD_DECORATION_OPTIONS)[number]) => {
			if (sourceMode) {
				insertSourceCode(
					format === 'legacy' ? `${SECTION_SIGN}${option.legacyCode}` : `<${option.miniMessageTag}>`,
				);
				return;
			}
			applyDecoration(option.key);
		},
		[applyDecoration, format, insertSourceCode, sourceMode],
	);

	const handleCustomColorChange = React.useCallback(
		(event: React.ChangeEvent<HTMLInputElement>) => {
			if (sourceMode) {
				insertSourceCode(`<${event.target.value}>`);
				return;
			}
			applyColor({ color: event.target.value, colorToken: event.target.value });
		},
		[applyColor, insertSourceCode, sourceMode],
	);

	const handleShadowChange = React.useCallback(
		(event: React.ChangeEvent<HTMLInputElement>) => {
			if (sourceMode) {
				insertSourceCode(`<shadow:${event.target.value}>`);
				return;
			}
			applyShadow(event.target.value);
		},
		[applyShadow, insertSourceCode, sourceMode],
	);

	const toolbarMouseDown = React.useCallback((event: React.MouseEvent) => {
		event.preventDefault();
	}, []);

	return (
		<div className={cn('space-y-4 max-w-3xl', className)}>
			<div className='flex flex-wrap items-start justify-between gap-3'>
				<div className='min-w-0 flex-1 space-y-1'>
					<div className='flex flex-wrap items-center gap-2'>
						<p className='text-base leading-snug font-semibold'>{label}</p>
						{labelAddon}
					</div>
					<div className='text-sm text-muted-foreground'>{description}</div>
				</div>
				{advancedMode && (
					<SegmentedControl
						size='sm'
						aria-label='Editing mode'
						value={sourceMode ? 'source' : 'editor'}
						onValueChange={(mode) => setSourceMode(mode === 'source')}
						options={EDIT_MODE_OPTIONS}
						onItemMouseDown={toolbarMouseDown}
					/>
				)}
			</div>

			<div className='space-y-3'>
				<MotdToolbar
					format={format}
					disabled={isLocked}
					activeStyle={sourceMode ? null : pendingStyle}
					onMouseDown={toolbarMouseDown}
					onAlign={applyAlignment}
					onDecoration={handleDecorationOption}
					onColor={handleColorOption}
					onCustomColorChange={handleCustomColorChange}
					onShadowChange={handleShadowChange}
				/>

				<div
					className={cn(
						'flex items-start gap-[6px] overflow-hidden rounded-lg border-2 bg-black p-2 text-[#aaaaaa] shadow-xs transition-colors focus-within:border-ring focus-within:ring-ring/50 focus-within:ring-[3px]',
						isLocked && 'opacity-60',
					)}>
					{icon}
					{/* Vanilla's server-list entry at GUI scale 2: a 64px icon with the text 6px to its
					    right. The name sits at +2px and the MOTD rows at +24px and +42px, each row 18px
					    tall in a 16px font. The 528px width is the 264px line budget doubled. The
					    remaining-characters hint sits just outside it so it never covers the text. */}
					<div className='w-[528px] min-w-0 shrink'>
						{title && (
							<p className='mt-0.5 mb-1 h-[18px] truncate font-minecraft text-[16px] leading-[18px] text-white'>
								{title}
							</p>
						)}
						{(sourceMode ? sourceLines : richLines).map((_, lineIndex) => {
							const stat = lineStats[lineIndex];
							const remaining = Math.max(0, stat.max - stat.used);
							const lineClassName = cn(
								'h-[18px] rounded-none p-0 text-[16px] leading-[18px] outline-none',
								isLocked ? 'cursor-not-allowed' : 'cursor-text',
							);

							return (
								<div key={`motd-line-${lineIndex}`} className='relative'>
									{!sourceMode ? (
										<div
											ref={(node) => {
												lineRefs.current[lineIndex] = node;
											}}
											data-motd-line={lineIndex}
											role='textbox'
											aria-label={`${label} line ${lineIndex + 1}`}
											aria-multiline='false'
											contentEditable={!isLocked}
											suppressContentEditableWarning
											spellCheck={false}
											data-placeholder={
												lineIndex === 0 ? 'Server message line 1' : 'Server message line 2'
											}
											className={cn(
												lineClassName,
												'font-minecraft whitespace-pre-wrap empty:before:text-white/35 empty:before:content-[attr(data-placeholder)]',
												activeLine === lineIndex && 'bg-white/[0.07]',
											)}
											style={{
												letterSpacing: MOTD_LETTER_SPACING,
												wordSpacing: MOTD_WORD_SPACING,
											}}
											onBeforeInput={handleBeforeInput}
											onInput={handleRichInput}
											onFocus={() => {
												setActiveLine(lineIndex);
												window.requestAnimationFrame(captureSelection);
											}}
											onMouseUp={captureSelection}
											onKeyUp={captureSelection}
											onKeyDown={(event) => handleLineKeyDown(event, lineIndex)}
											onPaste={handlePaste}
										/>
									) : (
										<input
											ref={(node) => {
												sourceRefs.current[lineIndex] = node;
											}}
											type='text'
											value={sourceLines[lineIndex]}
											spellCheck={false}
											disabled={isLocked}
											aria-label={`${label} source line ${lineIndex + 1}`}
											placeholder={
												lineIndex === 0
													? 'Server message line 1 (codes shown)'
													: 'Server message line 2 (codes shown)'
											}
											className={cn(
												lineClassName,
												'block w-full bg-transparent font-mono placeholder:text-white/35',
												activeSourceLine === lineIndex && 'bg-white/[0.07]',
											)}
											onFocus={() => setActiveSourceLine(lineIndex)}
											onChange={(event) => updateSourceLine(lineIndex, event.target.value)}
										/>
									)}
									{remaining <= REMAINING_HINT_THRESHOLD && (
										<span
											className='pointer-events-none absolute top-0 left-full ml-1.5 font-minecraft text-xs leading-[18px] text-[#ffaa00]'
											title={`${remaining} characters left on this line`}>
											{remaining}
										</span>
									)}
								</div>
							);
						})}
					</div>
				</div>
			</div>
		</div>
	);
};

export default MotdEditor;
