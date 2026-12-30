import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';

// `text-destructive` must stay readable on the dark theme's surfaces (BUG-121).

const css = readFileSync('src/index.css', 'utf8').replace(/\r\n/g, '\n');
const dark = css.slice(css.indexOf('.dark {'), css.indexOf('@layer base'));

/** Relative luminance of a `--name: oklch(L% C h)` variable in the dark theme. */
const luminance = (name: string): number => {
	const match = new RegExp(`--${name}: oklch\\(([\\d.]+)(%?) ([\\d.]+) ([\\d.]+)\\)`).exec(dark);
	if (!match) throw new Error(`--${name} is not an oklch color in .dark`);
	const L = Number(match[1]) / (match[2] ? 100 : 1);
	const C = Number(match[3]);
	const hue = (Number(match[4]) * Math.PI) / 180;
	const a = C * Math.cos(hue);
	const b = C * Math.sin(hue);
	const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
	const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
	const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
	const clip = (value: number) => Math.min(1, Math.max(0, value));
	return (
		0.2126 * clip(4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s) +
		0.7152 * clip(-1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s) +
		0.0722 * clip(-0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s)
	);
};

describe('destructive text color', () => {
	it('is what `text-destructive` uses (BUG-121)', () => {
		expect(css).toContain('--text-color-destructive: var(--destructive-text);');
	});

	it.each(['background', 'card', 'popover', 'secondary'])('reaches 4.5:1 on the dark %s (BUG-121)', (surface) => {
		const ratio = (luminance('destructive-text') + 0.05) / (luminance(surface) + 0.05);
		expect(ratio).toBeGreaterThanOrEqual(4.5);
	});
});
