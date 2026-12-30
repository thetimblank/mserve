import type {
	ManagedConfigPropertyDefinition,
	ManagedServerConfigFileDefinition,
} from '@/lib/server-config-files';

import type { PropertyValues } from './types';
import { defaultValueToString, parsePropertyNumber } from './utils';

/**
 * server.properties keys mserve sets on every start while it manages RCON
 * (`ensure_rcon_enabled` in the backend; on unless the server's RCON settings
 * turn it off). An edit to them would be undone silently, so the editor shows
 * them read-only and never writes a change to them.
 */
const MSERVE_MANAGED_PROPERTY_KEYS: ReadonlySet<string> = new Set(['enable-rcon', 'broadcast-rcon-to-ops']);

/** Matched without case, so a misspelled `Enable-RCON` (which the server ignores) is read-only too. */
export const isMserveManagedPropertyKey = (key: string) => MSERVE_MANAGED_PROPERTY_KEYS.has(key.toLowerCase());

const isPropertiesSpace = (char: string | undefined) => char === ' ' || char === '\t' || char === '\f';

/** A line ending in an odd number of backslashes continues on the next one. */
const continuesOnNextLine = (line: string) => (line.match(/\\+$/)?.[0].length ?? 0) % 2 === 1;

/** Parses `.properties` lines, without the spaces around the values. */
export const parsePropertiesMap = (content: string) =>
	new Map(Array.from(parseRawPropertiesMap(content), ([key, value]) => [key, value.trim()] as const));

/**
 * Parses `.properties` lines the way Java's `Properties.load` does (which is how
 * the server reads them): the key ends at the first unescaped `=`, `:` or
 * whitespace, so `key value` and a bare `key` (empty value) are valid too.
 * Spaces after a value belong to it.
 */
export const parseRawPropertiesMap = (content: string) => {
	const values = new Map<string, string>();
	const physicalLines = content.split(/\r?\n/);

	for (let index = 0; index < physicalLines.length; index += 1) {
		const rawLine = physicalLines[index];
		let line = rawLine.trimStart();
		if (!line || line.startsWith('#') || line.startsWith('!')) {
			continue;
		}
		while (continuesOnNextLine(line) && index + 1 < physicalLines.length) {
			index += 1;
			line = line.slice(0, -1) + physicalLines[index].trimStart();
		}
		// Nothing left to continue with: Java drops the backslash.
		if (continuesOnNextLine(line)) line = line.slice(0, -1);

		let keyEnd = 0;
		while (keyEnd < line.length) {
			const char = line[keyEnd];
			if (char === '\\') {
				keyEnd += 2;
				continue;
			}
			if (char === '=' || char === ':' || isPropertiesSpace(char)) break;
			keyEnd += 1;
		}

		const key = line.slice(0, keyEnd);
		if (!key) {
			throw new Error(`Invalid properties line: ${rawLine}`);
		}

		let valueStart = keyEnd;
		while (isPropertiesSpace(line[valueStart])) valueStart += 1;
		if (line[valueStart] === '=' || line[valueStart] === ':') valueStart += 1;
		while (isPropertiesSpace(line[valueStart])) valueStart += 1;

		values.set(key, line.slice(valueStart));
	}

	return values;
};

export const serializePropertiesMap = (values: Map<string, string>, featuredKeys: string[]) => {
	const orderedKeys: string[] = [];
	const orderedKeySet = new Set<string>();

	for (const key of featuredKeys) {
		if (values.has(key) && !orderedKeySet.has(key)) {
			orderedKeys.push(key);
			orderedKeySet.add(key);
		}
	}

	for (const key of Array.from(values.keys()).sort((left, right) => left.localeCompare(right))) {
		if (orderedKeySet.has(key)) continue;
		orderedKeys.push(key);
		orderedKeySet.add(key);
	}

	return `${orderedKeys
		.map((key) => {
			const line = `${key}=${values.get(key) ?? ''}`;
			// A lone backslash at the end would pull the next key into this value.
			return continuesOnNextLine(line) ? `${line}\\` : line;
		})
		.join('\n')}\n`;
};

/**
 * The value a featured field shows for the file's. Spaces around a number,
 * checkbox or option are left out, and pre-1.14 servers write enums as numeric
 * ids (`gamemode=0`), shown as the named option.
 */
const shownPropertyValue = (property: ManagedConfigPropertyDefinition, sourceValue: string) => {
	if (property.type === 'string') return sourceValue;
	const value = sourceValue.trim();
	if (property.type !== 'enum') return value;
	const option = property.options?.find(
		(candidate) => candidate.legacyValue !== undefined && candidate.legacyValue === value,
	);
	return option?.value ?? value;
};

export const parseServerPropertiesEditorState = (
	content: string,
	properties: ManagedConfigPropertyDefinition[],
) => {
	const sourceValues = parseRawPropertiesMap(content);
	const values: PropertyValues = Object.fromEntries(sourceValues.entries());

	for (const property of properties) {
		const sourceValue = sourceValues.get(property.key);
		if (sourceValue !== undefined) values[property.key] = shownPropertyValue(property, sourceValue);
	}

	return { sourceValues, values };
};

/**
 * @param rconManaged whether mserve manages RCON for the server (mserve.json
 * `rcon_enabled`, on by default). While it does, edits to its RCON keys are
 * dropped; with RCON turned off they save like any other key.
 */
export const createServerPropertiesContent = (
	sourceValues: Map<string, string>,
	values: PropertyValues,
	definition: ManagedServerConfigFileDefinition,
	rconManaged = true,
) => {
	const nextValues = new Map(sourceValues);

	for (const [key, value] of Object.entries(values)) {
		if (rconManaged && isMserveManagedPropertyKey(key)) continue;
		nextValues.set(key, value);
	}

	for (const property of definition.featuredProperties) {
		const currentValue = values[property.key]?.trim() ?? '';
		const sourceValue = sourceValues.get(property.key);

		// A field the user didn't touch is kept as the file has it, even when it
		// isn't valid, so it never blocks saving another one.
		if (sourceValue !== undefined && values[property.key] === shownPropertyValue(property, sourceValue)) {
			nextValues.set(property.key, sourceValue);
			continue;
		}

		// The editor shows a boolean the file lacks as its default, so that value
		// means "not set" too.
		if (
			property.type === 'boolean' &&
			!sourceValues.has(property.key) &&
			currentValue === defaultValueToString(property.defaultValue)
		) {
			nextValues.delete(property.key);
			continue;
		}

		// A field that is blank because the file has no such line, or an empty one,
		// is "not set". Keep it that way rather than invent 0, false or an invalid
		// option, so the server falls back to its own default. A field the user
		// cleared is validated below like any other edit.
		if (currentValue === '') {
			if (!sourceValues.has(property.key)) {
				nextValues.delete(property.key);
				continue;
			}
			if (sourceValues.get(property.key) === '') {
				nextValues.set(property.key, '');
				continue;
			}
		}

		if (property.type === 'number') {
			nextValues.set(property.key, parsePropertyNumber(property, currentValue));
			continue;
		}

		if (property.type === 'boolean') {
			nextValues.set(property.key, currentValue.toLowerCase() === 'true' ? 'true' : 'false');
			continue;
		}

		if (property.type === 'enum') {
			const option = property.options?.find((candidate) => candidate.value === currentValue);
			if (!option) {
				throw new Error(`${property.label} must be one of the supported options.`);
			}
			const writtenAsLegacyId = property.options?.some(
				(candidate) => candidate.legacyValue !== undefined && candidate.legacyValue === sourceValue?.trim(),
			);
			nextValues.set(property.key, writtenAsLegacyId ? (option.legacyValue ?? option.value) : option.value);
			continue;
		}

		if (property.type === 'string') {
			nextValues.set(property.key, values[property.key] ?? '');
		}
	}

	return serializePropertiesMap(
		nextValues,
		definition.featuredProperties.map((property) => property.key),
	);
};
