import React from 'react';
import { Link } from 'react-router-dom';
import { type LegalInline, parseLegalDocument } from '@/lib/legal-documents';

/** Where a link from one document to the other leads inside the app. */
const APP_ROUTES: Readonly<Record<string, string>> = {
	'PRIVACY.md': '/settings#privacy',
	'TERMS.md': '/settings#terms',
};

const LINK_CLASS_NAME = 'font-medium text-foreground underline underline-offset-4';

const Inline: React.FC<{ content: LegalInline[] }> = ({ content }) =>
	content.map((part, index) => {
		if (part.type === 'strong') {
			return (
				<strong key={index} className='font-semibold text-foreground'>
					{part.text}
				</strong>
			);
		}
		if (part.type === 'code') {
			return (
				<code key={index} className='rounded bg-muted px-1 py-0.5 font-mono text-xs wrap-anywhere'>
					{part.text}
				</code>
			);
		}
		if (part.type === 'link') {
			const route = APP_ROUTES[part.href];
			return route ? (
				<Link key={index} to={route} className={LINK_CLASS_NAME}>
					{part.text}
				</Link>
			) : (
				// The opener plugin sends `_blank` links to the system browser.
				<a key={index} href={part.href} target='_blank' rel='noreferrer' className={LINK_CLASS_NAME}>
					{part.text}
				</a>
			);
		}
		return part.text;
	});

/** TERMS.md or PRIVACY.md as text. Its headings continue below the page's own `h2` title. */
export const LegalDocument: React.FC<{ markdown: string }> = ({ markdown }) => {
	const blocks = React.useMemo(() => parseLegalDocument(markdown), [markdown]);
	return (
		<article className='max-w-prose space-y-3 leading-relaxed text-muted-foreground'>
			{blocks.map((block, index) => {
				if (block.type === 'heading') {
					return block.level === 2 ? (
						<h3 key={index} className='pt-6 text-lg font-bold text-foreground'>
							<Inline content={block.content} />
						</h3>
					) : (
						<h4 key={index} className='pt-3 font-semibold text-foreground'>
							<Inline content={block.content} />
						</h4>
					);
				}
				if (block.type === 'list') {
					return (
						<ul key={index} className='list-disc space-y-1.5 pl-5'>
							{block.items.map((item, itemIndex) => (
								<li key={itemIndex}>
									<Inline content={item} />
								</li>
							))}
						</ul>
					);
				}
				return (
					<p key={index}>
						<Inline content={block.content} />
					</p>
				);
			})}
		</article>
	);
};
