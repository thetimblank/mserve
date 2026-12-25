/**
 * Edits single values of a YAML config (BungeeCord's config.yml, spigot.yml,
 * Paper's configs) through the YAML document, so comments, key order and
 * quoting survive.
 */
import { parse as parseYaml, parseDocument, type Document } from 'yaml';

const canonical = (value: unknown): string => {
	if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`;
	if (value && typeof value === 'object' && !(value instanceof Date)) {
		const record = value as Record<string, unknown>;
		return `{${Object.keys(record)
			.sort()
			.map((key) => `${JSON.stringify(key)}:${canonical(record[key])}`)
			.join(',')}}`;
	}
	return JSON.stringify(value) ?? 'undefined';
};

export const isRecord = (value: unknown): value is Record<string, unknown> =>
	Boolean(value) && typeof value === 'object' && !Array.isArray(value);

/** The file's values (`{}` for a missing or empty one). Throws on text that isn't a YAML mapping. */
export const readYaml = (text: string | null): Record<string, unknown> => {
	if (text === null) return {};
	const value: unknown = parseYaml(text);
	if (value === null || value === undefined) return {};
	if (!isRecord(value)) throw new Error('The file is not a YAML mapping.');
	return value;
};

export const getPath = (root: unknown, path: (string | number)[]): unknown =>
	path.reduce<unknown>((value, key) => (value && typeof value === 'object' ? (value as never)[key] : undefined), root);

export type YamlEditor = {
	get: (path: (string | number)[]) => unknown;
	/** Sets `value`, creating the maps above it. Leaves an equal value as it is written. */
	set: (path: (string | number)[], value: unknown) => void;
	remove: (path: (string | number)[]) => void;
};

const editorFor = (document: Document): YamlEditor => {
	const get: YamlEditor['get'] = (path) => getPath(document.toJS() ?? {}, path);
	return {
		get,
		set: (path, value) => {
			const current = get(path);
			if (current !== undefined && canonical(current) === canonical(value)) return;
			// A key written without a value (`settings:`) can't hold children.
			for (let length = 1; length < path.length; length += 1) {
				const parent = path.slice(0, length);
				if (document.hasIn(parent) && get(parent) === null) document.deleteIn(parent);
			}
			document.setIn(path, value !== null && typeof value === 'object' ? document.createNode(value) : value);
		},
		remove: (path) => {
			if (get(path) !== undefined) document.deleteIn(path);
		},
	};
};

/** Whether lists are written under their key with no extra indent, as SnakeYAML writes them. */
const hasFlushLists = (text: string) => /^( *)[^ #\n-][^\n]*:[ \t]*\r?\n\1- /m.test(text);

/**
 * Applies `edit` to the file. Returns the new text, or `null` when no value
 * changed (so the file is left alone).
 */
export const editYaml = (text: string | null, edit: (editor: YamlEditor) => void): string | null => {
	const before = readYaml(text);
	const document = parseDocument(text ?? '');
	if (document.errors.length > 0) throw new Error(document.errors[0].message);

	edit(editorFor(document));
	if (canonical(before) === canonical(document.toJS() ?? {})) return null;

	const next = document.toString({
		indentSeq: text === null ? false : !hasFlushLists(text),
		lineWidth: 0,
		flowCollectionPadding: false,
	});
	return text?.includes('\r\n') ? next.replace(/\r?\n/g, '\r\n') : next;
};
