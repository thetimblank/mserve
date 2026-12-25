/**
 * The Terms of Service and the Privacy Policy: TERMS.md and PRIVACY.md, bundled so
 * Settings shows them offline. The same files are the public copies on GitHub.
 */
import privacyPolicy from '../../PRIVACY.md?raw';
import termsOfService from '../../TERMS.md?raw';

export type LegalInline =
	| { type: 'text'; text: string }
	| { type: 'strong'; text: string }
	| { type: 'code'; text: string }
	| { type: 'link'; text: string; href: string };

export type LegalBlock =
	| { type: 'heading'; level: 2 | 3; content: LegalInline[] }
	| { type: 'paragraph'; content: LegalInline[] }
	| { type: 'list'; items: LegalInline[][] };

export const TERMS_OF_SERVICE = termsOfService;
export const PRIVACY_POLICY = privacyPolicy;

const INLINE_PATTERN = /\*\*([^*]+)\*\*|`([^`]+)`|\[([^\]]+)\]\(([^)\s]+)\)/g;

const parseInline = (text: string): LegalInline[] => {
	const parts: LegalInline[] = [];
	let end = 0;
	for (const match of text.matchAll(INLINE_PATTERN)) {
		if (match.index > end) parts.push({ type: 'text', text: text.slice(end, match.index) });
		const [whole, strong, code, linkText, href] = match;
		if (strong) parts.push({ type: 'strong', text: strong });
		else if (code) parts.push({ type: 'code', text: code });
		else parts.push({ type: 'link', text: linkText, href });
		end = match.index + whole.length;
	}
	if (end < text.length) parts.push({ type: 'text', text: text.slice(end) });
	return parts;
};

/**
 * The Markdown the two documents use: `##` and `###` headings, `-` lists, and paragraphs
 * and items on one line each, with bold, code and links. The `#` title is left out: the
 * page that shows the document has its own.
 */
export const parseLegalDocument = (markdown: string): LegalBlock[] => {
	const blocks: LegalBlock[] = [];
	for (const line of markdown.split(/\r?\n/)) {
		const text = line.trim();
		if (!text || text.startsWith('# ')) continue;
		const heading = /^(##|###) (.+)$/.exec(text);
		const previous = blocks[blocks.length - 1];
		if (heading) {
			blocks.push({ type: 'heading', level: heading[1] === '##' ? 2 : 3, content: parseInline(heading[2]) });
		} else if (text.startsWith('- ')) {
			const item = parseInline(text.slice(2));
			if (previous?.type === 'list') previous.items.push(item);
			else blocks.push({ type: 'list', items: [item] });
		} else {
			blocks.push({ type: 'paragraph', content: parseInline(text) });
		}
	}
	return blocks;
};
