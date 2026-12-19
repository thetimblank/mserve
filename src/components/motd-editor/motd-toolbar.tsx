import * as React from 'react';
import {
	AlignCenter,
	AlignLeft,
	AlignRight,
	Bold,
	Italic,
	Paintbrush,
	Palette,
	Shuffle,
	Strikethrough,
	Underline,
} from 'lucide-react';
import { Button } from '@/components/ui/button';
import { ButtonGroup } from '@/components/ui/button-group';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import {
	MOTD_COLOR_OPTIONS,
	MOTD_DECORATION_OPTIONS,
	type MotdAlignment,
	type MotdDecorationKey,
	type MotdFormat,
	type MotdPreviewStyle,
} from '@/lib/motd-format';

const decorationIcon = (key: MotdDecorationKey) => {
	if (key === 'bold') return <Bold className='size-3.5' />;
	if (key === 'italic') return <Italic className='size-3.5' />;
	if (key === 'underlined') return <Underline className='size-3.5' />;
	if (key === 'strikethrough') return <Strikethrough className='size-3.5' />;
	return <Shuffle className='size-3.5' />;
};

/** A native color input trimmed to fit inside a 24px toolbar control. */
const COLOR_PICKER_CLASS =
	'size-3.5 cursor-pointer rounded-sm border-0 bg-transparent p-0 [&::-webkit-color-swatch]:rounded-sm [&::-webkit-color-swatch]:border-0 [&::-webkit-color-swatch-wrapper]:p-0';

type MotdToolbarProps = {
	format: MotdFormat;
	disabled: boolean;
	/** The style new text gets, to highlight its decorations. `null` in source mode. */
	activeStyle: MotdPreviewStyle | null;
	/** Keeps the editor's focus and selection while a control is clicked. */
	onMouseDown: (event: React.MouseEvent) => void;
	onAlign: (alignment: MotdAlignment) => void;
	onDecoration: (option: (typeof MOTD_DECORATION_OPTIONS)[number]) => void;
	onColor: (option: (typeof MOTD_COLOR_OPTIONS)[number]) => void;
	onCustomColorChange: (event: React.ChangeEvent<HTMLInputElement>) => void;
	onShadowChange: (event: React.ChangeEvent<HTMLInputElement>) => void;
};

/** Alignment, decorations and colors for the MOTD editor. */
export const MotdToolbar: React.FC<MotdToolbarProps> = ({
	format,
	disabled,
	activeStyle,
	onMouseDown,
	onAlign,
	onDecoration,
	onColor,
	onCustomColorChange,
	onShadowChange,
}) => (
	<>
		<div className='flex flex-wrap items-center gap-2'>
			<ButtonGroup>
				<Tooltip>
					<TooltipTrigger asChild>
						<Button
							type='button'
							variant='secondary'
							size='icon-xs'
							onMouseDown={onMouseDown}
							onClick={() => onAlign('left')}
							disabled={disabled}
							aria-label='Align left'>
							<AlignLeft className='size-3.5' />
						</Button>
					</TooltipTrigger>
					<TooltipContent>Align left</TooltipContent>
				</Tooltip>
				<Tooltip>
					<TooltipTrigger asChild>
						<Button
							type='button'
							variant='secondary'
							size='icon-xs'
							onMouseDown={onMouseDown}
							onClick={() => onAlign('center')}
							disabled={disabled}
							aria-label='Align center'>
							<AlignCenter className='size-3.5' />
						</Button>
					</TooltipTrigger>
					<TooltipContent>Align center</TooltipContent>
				</Tooltip>
				<Tooltip>
					<TooltipTrigger asChild>
						<Button
							type='button'
							variant='secondary'
							size='icon-xs'
							onMouseDown={onMouseDown}
							onClick={() => onAlign('right')}
							disabled={disabled}
							aria-label='Align right'>
							<AlignRight className='size-3.5' />
						</Button>
					</TooltipTrigger>
					<TooltipContent>Align right</TooltipContent>
				</Tooltip>
			</ButtonGroup>

			<ButtonGroup>
				{MOTD_DECORATION_OPTIONS.map((option) => (
					<Tooltip key={option.label}>
						<TooltipTrigger asChild>
							<Button
								type='button'
								variant={activeStyle?.[option.key] ? 'default' : 'secondary'}
								size='icon-xs'
								onMouseDown={onMouseDown}
								onClick={() => onDecoration(option)}
								disabled={disabled}
								aria-label={option.label}>
								{decorationIcon(option.key)}
							</Button>
						</TooltipTrigger>
						<TooltipContent>{option.label}</TooltipContent>
					</Tooltip>
				))}
			</ButtonGroup>

			{format === 'minimessage' && (
				<div className='flex h-6 items-center gap-1.5 rounded-md border-2 px-1.5'>
					<Palette className='size-3 text-muted-foreground' />
					<input
						type='color'
						className={COLOR_PICKER_CLASS}
						onChange={onCustomColorChange}
						disabled={disabled}
						aria-label='Custom text color'
					/>
				</div>
			)}

			{format === 'minimessage' && (
				<div className='flex h-6 items-center gap-1.5 rounded-md border-2 px-1.5'>
					<Paintbrush className='size-3 text-muted-foreground' />
					<input
						type='color'
						className={COLOR_PICKER_CLASS}
						onChange={onShadowChange}
						disabled={disabled}
						aria-label='Text shadow color'
					/>
				</div>
			)}
		</div>

		<div className='grid w-fit grid-cols-8 gap-1'>
			{MOTD_COLOR_OPTIONS.map((option) => (
				<Tooltip key={option.label}>
					<TooltipTrigger asChild>
						<button
							type='button'
							aria-label={option.label}
							className='size-6 cursor-pointer rounded-md border-2 border-border shadow-xs transition-transform outline-none hover:scale-110 focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50'
							style={{ backgroundColor: option.hex }}
							onMouseDown={onMouseDown}
							onClick={() => onColor(option)}
							disabled={disabled}
						/>
					</TooltipTrigger>
					<TooltipContent>{option.label}</TooltipContent>
				</Tooltip>
			))}
		</div>
	</>
);
