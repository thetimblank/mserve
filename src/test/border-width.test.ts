import ts from 'typescript';
import { describe, expect, it } from 'vitest';

// Borders and dividers in mserve are 2px. This catches a 1px one coming back, most likely
// from a freshly added shadcn component (`border`, `divide-y`, a `h-px` separator).

const sources = import.meta.glob<string>(['../**/*.{ts,tsx}', '!../**/*.test.{ts,tsx}'], {
	query: '?raw',
	import: 'default',
	eager: true,
});

const THIN_BORDER = /^!?(border(-[trblxyse])?(-1|-\[1px\])?|divide-[xy](-1|-\[1px\])?)!?$/;
const THIN_LINE = /^[hw]-px$/;

/** The utility without its variants: `[&_tr]:dark:border-t` gives `border-t`. */
const stripVariants = (token: string) => token.slice(token.search(/[^:]*(\[[^\]]*\])?!?$/));

const findThinBorders = (code: string, fileName = 'file.tsx'): string[] => {
	const found: string[] = [];
	const visit = (node: ts.Node) => {
		// String literals only, so comments and JSX text ("world border") are never read.
		if (ts.isStringLiteralLike(node) || ts.isTemplateLiteralToken(node)) {
			const tokens = node.text.split(/\s+/).filter(Boolean);
			// A capitalised word means UI copy, not a class list.
			if (!tokens.some((token) => /^[A-Z]/.test(token))) {
				const isLine = tokens.includes('bg-border');
				for (const token of tokens) {
					const utility = stripVariants(token);
					if (THIN_BORDER.test(utility) || (isLine && THIN_LINE.test(utility))) found.push(token);
				}
			}
		}
		ts.forEachChild(node, visit);
	};
	visit(ts.createSourceFile(fileName, code, ts.ScriptTarget.Latest));
	return found;
};

describe('border widths', () => {
	it('spots 1px borders, dividers and separator lines', () => {
		const code = `
			// a border in a comment
			const a = cn('rounded-md border', open && 'dark:border-t', \`divide-y \${x}\`);
			const b = <hr className='[&_tr]:border-b bg-border data-[orientation=vertical]:w-px' />;
		`;
		expect(findThinBorders(code)).toEqual([
			'border',
			'dark:border-t',
			'divide-y',
			'[&_tr]:border-b',
			'data-[orientation=vertical]:w-px',
		]);
	});

	it('leaves 2px borders, colours and UI copy alone', () => {
		const code = `
			const a = 'border-2 border-t-0 border-border divide-y-2 border-dashed h-px';
			const b = <p title='The world border moved'>Set the world border</p>;
		`;
		expect(findThinBorders(code)).toEqual([]);
	});

	it('finds none in the app', () => {
		const files = Object.entries(sources);
		expect(files.length).toBeGreaterThan(100);
		const offenders = files.flatMap(([file, code]) =>
			findThinBorders(code, file).map((token) => `${file}: ${token}`),
		);
		expect(offenders, 'Use the 2px utility instead (border-2, border-t-2, divide-y-2, h-0.5)').toEqual([]);
	});
});
