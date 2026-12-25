import React from 'react';
import { parseReleaseNotes } from '@/lib/release-notes';
import { cn } from '@/lib/utils';

/** Release notes as headings and bullets. Renders text only, never HTML. */
export const ReleaseNotes: React.FC<{ notes: string; className?: string }> = ({ notes, className }) => (
	<div className={cn('space-y-2 text-sm wrap-break-word', className)}>
		{parseReleaseNotes(notes).map((block, index) => {
			if (block.type === 'heading') {
				return (
					<p key={index} className='pt-2 font-semibold first:pt-0'>
						{block.text}
					</p>
				);
			}
			if (block.type === 'list') {
				return (
					<ul key={index} className='list-disc space-y-1 pl-5 text-muted-foreground'>
						{block.items.map((item, itemIndex) => (
							<li key={itemIndex}>{item}</li>
						))}
					</ul>
				);
			}
			return (
				<p key={index} className='text-muted-foreground'>
					{block.text}
				</p>
			);
		})}
	</div>
);
