import { parse as parseYaml } from 'yaml';

/**
 * BungeeCord's (and Waterfall's) `config.yml` keeps the server-list message as
 * `motd` on each entry of `listeners`. Rewriting the whole file through a YAML
 * serializer would drop every comment and restyle it, so the message is patched
 * line by line instead: only the `motd:` entries change, everything else stays
 * byte for byte. The result is parsed again and must equal the original with
 * just the messages replaced, or the patch is refused.
 */

/** BungeeCord's own default for a listener without a `motd`. */
export const BUNGEE_DEFAULT_MOTD = '&1Another Bungee server';

type Line = {
	/** The line without its terminator. */
	text: string;
	/** `\n`, `\r\n` or `''` (the last line of a file without a final newline). */
	eol: string;
};

type Entry = {
	key: string;
	/** First and last line of the entry, comments and blank lines after it excluded. */
	start: number;
	end: number;
	/** Text before the key on its first line (indent, plus `- ` on an item's first line). */
	prefix: string;
	/** The key as written, quotes included. */
	keyText: string;
	/** Everything after the `:` on the first line. */
	rest: string;
};

type Item = {
	/** The line after the item's last entry, where a missing `motd` goes. */
	lastEntryLine: number;
	keyIndent: number;
	entries: Entry[];
};

export class BungeeConfigPatchError extends Error {}

/** The file is valid, but laid out in a way the line patch doesn't handle. */
export class BungeeConfigLayoutError extends BungeeConfigPatchError {}

const unsupported = () =>
	new BungeeConfigLayoutError(
		'mserve cannot edit the message in this config.yml safely. Edit the motd of each listener in config.yml instead.',
	);

const KEY = /^([A-Za-z0-9_.-]+|'(?:[^']|'')*'|"(?:[^"\\]|\\.)*")[ \t]*:(?=[ \t]|$)/;
const LISTENERS_HEADER = /^(?:listeners|'listeners'|"listeners")[ \t]*:[ \t]*(?:#.*)?$/;

const indentOf = (text: string) => text.length - text.trimStart().length;
const isBlankOrComment = (text: string) => {
	const trimmed = text.trim();
	return trimmed === '' || trimmed.startsWith('#');
};
const isDashLine = (text: string, indent: number) =>
	indentOf(text) === indent && /^-(?:[ \t]|$)/.test(text.slice(indent));

const unquoteKey = (keyText: string) => {
	if (keyText.startsWith("'")) return keyText.slice(1, -1).replace(/''/g, "'");
	if (keyText.startsWith('"')) {
		try {
			return JSON.parse(keyText) as string;
		} catch {
			return null;
		}
	}
	return keyText;
};

const splitLines = (content: string): Line[] =>
	content.split(/(?<=\n)/).map((raw) => {
		const eol = raw.endsWith('\r\n') ? '\r\n' : raw.endsWith('\n') ? '\n' : '';
		return { text: raw.slice(0, raw.length - eol.length), eol };
	});

/** The line index after `start`'s entry ends: the last line, before `limit`, that is not a blank or comment. */
const lastContentLine = (lines: Line[], start: number, limit: number) => {
	let end = limit - 1;
	while (end > start && isBlankOrComment(lines[end].text)) end -= 1;
	return end;
};

/** Splits one `listeners` item (lines `start` to `limit`, exclusive) into its top-level entries. */
const indexItem = (lines: Line[], start: number, limit: number, seqIndent: number): Item => {
	const afterDash = lines[start].text.slice(seqIndent + 1);
	const inline = afterDash.trimStart();
	let keyIndent: number;
	if (inline === '' || inline.startsWith('#')) {
		const first = lines.slice(start + 1, limit).find((line) => !isBlankOrComment(line.text));
		if (!first) throw unsupported();
		keyIndent = indentOf(first.text);
	} else {
		keyIndent = seqIndent + 1 + (afterDash.length - inline.length);
	}
	if (keyIndent <= seqIndent) throw unsupported();

	const starts: Array<{ line: number; prefix: string; body: string }> = [];
	for (let index = start; index < limit; index += 1) {
		const { text } = lines[index];
		if (index === start) {
			if (inline !== '' && !inline.startsWith('#')) {
				starts.push({ line: index, prefix: text.slice(0, keyIndent), body: inline });
			}
			continue;
		}
		if (isBlankOrComment(text)) continue;
		const indent = indentOf(text);
		if (indent > keyIndent) continue;
		if (indent < keyIndent) throw unsupported();
		const body = text.slice(keyIndent);
		// A sequence written at its key's indent (`priorities:` then `- lobby`) belongs to that key.
		if (/^-(?:[ \t]|$)/.test(body)) {
			if (starts.length === 0) throw unsupported();
			continue;
		}
		starts.push({ line: index, prefix: text.slice(0, keyIndent), body });
	}

	const entries = starts.map(({ line, prefix, body }, position): Entry => {
		const match = KEY.exec(body);
		const key = match ? unquoteKey(match[1]) : null;
		if (!match || key === null) throw unsupported();
		const next = starts[position + 1]?.line ?? limit;
		return {
			key,
			start: line,
			end: lastContentLine(lines, line, next),
			prefix,
			keyText: match[1],
			rest: body.slice(match[0].length),
		};
	});
	if (entries.length === 0) throw unsupported();

	return { lastEntryLine: entries[entries.length - 1].end, keyIndent, entries };
};

/** Finds every item of the top-level `listeners` sequence. */
const indexListeners = (lines: Line[]): Item[] => {
	const header = lines.findIndex((line) => LISTENERS_HEADER.test(line.text));
	if (header === -1) throw unsupported();

	let seqIndent = -1;
	let blockEnd = lines.length;
	const itemStarts: number[] = [];
	for (let index = header + 1; index < lines.length; index += 1) {
		const { text } = lines[index];
		if (isBlankOrComment(text)) continue;
		if (seqIndent === -1) {
			seqIndent = indentOf(text);
			if (!isDashLine(text, seqIndent)) throw unsupported();
		}
		const indent = indentOf(text);
		if (indent < seqIndent || (indent === seqIndent && !isDashLine(text, seqIndent))) {
			blockEnd = index;
			break;
		}
		if (indent === seqIndent) itemStarts.push(index);
	}
	if (itemStarts.length === 0) throw unsupported();

	return itemStarts.map((start, position) =>
		indexItem(lines, start, itemStarts[position + 1] ?? blockEnd, seqIndent),
	);
};

/** The trailing `# comment` after a one-line scalar, with the space before it, or ''. */
const trailingComment = (rest: string) => {
	const value = rest.trimStart();
	let end: number;
	if (value.startsWith("'")) {
		end = 1;
		while (end < value.length) {
			if (value[end] === "'") {
				if (value[end + 1] !== "'") break;
				end += 1;
			}
			end += 1;
		}
		end += 1;
	} else if (value.startsWith('"')) {
		end = 1;
		while (end < value.length && value[end] !== '"') end += value[end] === '\\' ? 2 : 1;
		end += 1;
	} else {
		const match = /[ \t]#/.exec(value);
		return match ? value.slice(match.index) : '';
	}
	const after = value.slice(end);
	return /^[ \t]+#/.test(after) ? after : '';
};

const isPrintable = (code: number) =>
	(code >= 0x20 && code < 0x7f) ||
	(code >= 0xa0 && code <= 0xd7ff && code !== 0x2028 && code !== 0x2029) ||
	(code >= 0xe000 && code <= 0xfffd && code !== 0xfeff) ||
	code >= 0x10000;

const hex = (code: number, width: number) => code.toString(16).toUpperCase().padStart(width, '0');

/**
 * `value` as a YAML scalar BungeeCord reads back unchanged: single-quoted (how
 * BungeeCord writes it) when it is one printable line, else double-quoted with
 * escapes for line breaks and control characters.
 */
export const quoteYamlString = (value: string) => {
	const codes = Array.from(value, (char) => char.codePointAt(0) ?? 0);
	if (codes.every(isPrintable)) return `'${value.replace(/'/g, "''")}'`;

	const escaped = Array.from(value, (char) => {
		const code = char.codePointAt(0) ?? 0;
		if (char === '\\') return '\\\\';
		if (char === '"') return '\\"';
		if (char === '\n') return '\\n';
		if (char === '\t') return '\\t';
		if (char === '\r') return '\\r';
		if (isPrintable(code)) return char;
		if (code <= 0xff) return `\\x${hex(code, 2)}`;
		return code <= 0xffff ? `\\u${hex(code, 4)}` : `\\U${hex(code, 8)}`;
	});
	return `"${escaped.join('')}"`;
};

const canonical = (value: unknown): string => {
	if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
	if (value && typeof value === 'object' && !(value instanceof Date)) {
		const record = value as Record<string, unknown>;
		const keys = Object.keys(record).sort();
		return `{${keys.map((key) => `${JSON.stringify(key)}:${canonical(record[key])}`).join(',')}}`;
	}
	return JSON.stringify(value) ?? 'undefined';
};

const parseConfig = (content: string): Record<string, unknown> => {
	const parsed: unknown = parseYaml(content);
	if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) {
		throw new BungeeConfigPatchError('config.yml is not a YAML mapping.');
	}
	return parsed as Record<string, unknown>;
};

const getListeners = (config: Record<string, unknown>) => {
	const { listeners } = config;
	if (!Array.isArray(listeners) || listeners.length === 0) {
		throw new BungeeConfigPatchError('config.yml has no listeners.');
	}
	return listeners.map((listener) => {
		if (!listener || typeof listener !== 'object' || Array.isArray(listener)) {
			throw new BungeeConfigPatchError('A listener in config.yml is not a mapping.');
		}
		return listener as Record<string, unknown>;
	});
};

/**
 * The `motd` of each listener, in file order, as BungeeCord reads it (`&` codes,
 * real line breaks). A listener without one gets BungeeCord's default.
 */
export const readBungeeListenerMotds = (content: string): string[] =>
	getListeners(parseConfig(content)).map((listener) =>
		listener.motd === undefined || listener.motd === null ? BUNGEE_DEFAULT_MOTD : String(listener.motd),
	);

/**
 * Sets `motd` on every listener in `content` to `motd`, keeping the rest of the
 * file byte for byte. A listener without the key gets it as its last entry.
 * Throws a {@link BungeeConfigPatchError} for a layout it can't patch safely
 * (flow-style listeners, anchors, ...).
 */
export const patchBungeeListenersMotd = (content: string, motd: string): string => {
	const bom = content.startsWith('\uFEFF') ? '\uFEFF' : '';
	const body = content.slice(bom.length);
	const original = parseConfig(body);
	const listenerCount = getListeners(original).length;

	const lines = splitLines(body);
	const items = indexListeners(lines);
	if (items.length !== listenerCount) throw unsupported();

	const newline = body.includes('\r\n') ? '\r\n' : '\n';
	const valueText = quoteYamlString(motd);
	const replacements = new Map<number, { end: number; lines: Line[] }>();
	const insertions = new Map<number, Line>();

	for (const item of items) {
		const entries = item.entries.filter((entry) => entry.key === 'motd');
		if (entries.length > 1) throw unsupported();
		const [entry] = entries;
		if (entry) {
			const comment = entry.start === entry.end ? trailingComment(entry.rest) : '';
			replacements.set(entry.start, {
				end: entry.end,
				lines: [
					{
						text: `${entry.prefix}${entry.keyText}: ${valueText}${comment}`,
						eol: lines[entry.end].eol,
					},
				],
			});
			continue;
		}
		insertions.set(item.lastEntryLine, {
			text: `${' '.repeat(item.keyIndent)}motd: ${valueText}`,
			eol: lines[item.lastEntryLine].eol || '',
		});
	}

	const output: Line[] = [];
	for (let index = 0; index < lines.length; index += 1) {
		const replacement = replacements.get(index);
		if (replacement) {
			output.push(...replacement.lines);
			index = replacement.end;
		} else {
			output.push(lines[index]);
		}
		const inserted = insertions.get(index);
		if (inserted) {
			const previous = output[output.length - 1];
			// The file's last line has no newline: give it one, the new line ends the file.
			if (previous.eol === '') output[output.length - 1] = { ...previous, eol: newline };
			output.push(inserted);
		}
	}

	const patched = output.map((line) => `${line.text}${line.eol}`).join('');
	const expected = {
		...original,
		listeners: getListeners(original).map((listener) => ({ ...listener, motd })),
	};
	let reparsed: Record<string, unknown>;
	try {
		reparsed = parseConfig(patched);
	} catch {
		throw unsupported();
	}
	if (canonical(reparsed) !== canonical(expected)) throw unsupported();
	return `${bom}${patched}`;
};
