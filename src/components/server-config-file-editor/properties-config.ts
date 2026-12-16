import { getEditableMotdValue, getStoredMotdValue } from '@/lib/motd-format';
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

/**
 * Parses `.properties` lines the way Java's `Properties.load` does (which is how
 * the server reads them): the key ends at the first unescaped `=`, `:` or
 * whitespace, so `key value` and a bare `key` (empty value) are valid too.
 */
export const parsePropertiesMap = (content: string) => {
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

		values.set(key, line.slice(valueStart).trim());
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

	return `${orderedKeys.map((key) => `${key}=${values.get(key) ?? ''}`).join('\n')}\n`;
};

export const parseServerPropertiesEditorState = (
	content: string,
	properties: ManagedConfigPropertyDefinition[],
) => {
	const sourceValues = parsePropertiesMap(content);

	for (const property of properties) {
		if (property.editor !== 'motd') continue;

		sourceValues.set(
			property.key,
			getEditableMotdValue(sourceValues.get(property.key) ?? '', property.motdFormat ?? 'legacy'),
		);
	}

	const values: PropertyValues = Object.fromEntries(sourceValues.entries());

	// Pre-1.14 servers write enums as numeric ids (`gamemode=0`). Show the named
	// option; createServerPropertiesContent writes the id back.
	for (const property of properties) {
		if (property.type !== 'enum') continue;
		const option = property.options?.find(
			(candidate) => candidate.legacyValue !== undefined && candidate.legacyValue === values[property.key],
		);
		if (option) values[property.key] = option.value;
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
		if (property.editor === 'motd') {
			nextValues.set(
				property.key,
				getStoredMotdValue(values[property.key] ?? '', property.motdFormat ?? 'legacy'),
			);
			continue;
		}

		const currentValue = values[property.key]?.trim() ?? '';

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
			const sourceValue = sourceValues.get(property.key);
			const option = property.options?.find((candidate) => candidate.value === currentValue);
			if (!option) {
				// A value the user didn't touch is kept as written, so an unknown
				// option never blocks saving an unrelated field.
				if (currentValue === sourceValue) continue;
				throw new Error(`${property.label} must be one of the supported options.`);
			}
			const writtenAsLegacyId = property.options?.some(
				(candidate) => candidate.legacyValue !== undefined && candidate.legacyValue === sourceValue,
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
