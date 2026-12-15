import * as TOML from '@iarna/toml';

import { getEditableMotdValue, getStoredMotdValue } from '@/lib/motd-format';
import { patchTomlText } from '@/lib/toml-patch';
import type {
	ManagedConfigPropertyDefinition,
	ManagedServerConfigFileDefinition,
} from '@/lib/server-config-files';

import type { PropertyValues, TomlRoot, TomlValueKind } from './types';
import {
	createPropertyValues,
	defaultValueToString,
	isRecord,
	parseLineList,
	parsePropertyNumber,
	prettifyKey,
	stringifyStructuredValue,
} from './utils';

const parseTomlValue = (key: string, templateValue: unknown, value: string): unknown => {
	if (typeof templateValue === 'number') {
		const trimmed = value.trim();
		const parsed = Number(trimmed);
		if (!trimmed || !Number.isFinite(parsed)) {
			throw new Error(`${prettifyKey(key)} must be a valid number.`);
		}
		return parsed;
	}

	if (typeof templateValue === 'boolean') {
		return value.trim().toLowerCase() === 'true';
	}

	if (Array.isArray(templateValue)) {
		return parseLineList(value);
	}

	if (isRecord(templateValue)) {
		const trimmed = value.trim();
		if (!trimmed) return {};

		const parsed = JSON.parse(trimmed) as unknown;
		if (!isRecord(parsed)) {
			throw new Error('Advanced TOML object values must be valid JSON objects.');
		}
		return parsed;
	}

	return value;
};

export const inferTomlValueKind = (value: unknown): TomlValueKind => {
	if (typeof value === 'number') return 'number';
	if (typeof value === 'boolean') return 'boolean';
	if (Array.isArray(value)) return 'list';
	if (isRecord(value)) return 'json';
	return 'string';
};

const parseJsonTextarea = (property: ManagedConfigPropertyDefinition, input: string) => {
	const trimmed = input.trim();
	if (!trimmed) return {};

	const parsed = JSON.parse(trimmed) as unknown;
	if (!isRecord(parsed)) {
		throw new Error(`${property.label} must be a JSON object.`);
	}

	return parsed;
};

export const parseVelocityEditorState = (
	content: string,
	definition: ManagedServerConfigFileDefinition,
) => {
	const parsedRoot = TOML.parse(content) as TomlRoot;
	const serversTable = isRecord(parsedRoot.servers) ? parsedRoot.servers : {};
	const serverEntries: TomlRoot = { ...serversTable };
	delete serverEntries.try;

	const featuredKeySet = new Set(definition.featuredProperties.map((property) => property.key));
	const nextValues: PropertyValues = {};
	const nextRootKeys = Object.keys(parsedRoot).filter((key) => key !== 'servers');

	for (const property of definition.featuredProperties) {
		if (property.key === 'servers') {
			nextValues[property.key] = JSON.stringify(serverEntries, null, 2);
			continue;
		}

		if (property.key === 'try') {
			nextValues[property.key] = Array.isArray(serversTable.try)
				? serversTable.try.map((entry) => String(entry)).join('\n')
				: defaultValueToString(property.defaultValue);
			continue;
		}

		if (property.editor === 'motd') {
			nextValues[property.key] = getEditableMotdValue(
				String(parsedRoot[property.key] ?? defaultValueToString(property.defaultValue)),
				property.motdFormat ?? 'minimessage',
			);
			continue;
		}

		nextValues[property.key] = createPropertyValues([property], {
			[property.key]: parsedRoot[property.key],
		})[property.key];
	}

	for (const key of nextRootKeys) {
		if (featuredKeySet.has(key)) continue;
		nextValues[key] = stringifyStructuredValue(parsedRoot[key]);
	}

	return { root: parsedRoot, values: nextValues };
};

/** What parseVelocityEditorState shows for a featured key the file lacks. */
const missingKeyPlaceholder = (property: ManagedConfigPropertyDefinition) => {
	const fallback = defaultValueToString(property.defaultValue);
	return property.editor === 'motd'
		? getEditableMotdValue(fallback, property.motdFormat ?? 'minimessage')
		: fallback;
};

/**
 * A featured key the file lacks whose field is blank or still shows the
 * placeholder was never set by the user. Leave it out rather than invent 0,
 * false, a default or an invalid option, so Velocity uses its own default.
 */
const isUnsetMissingKey = (
	property: ManagedConfigPropertyDefinition,
	table: TomlRoot,
	value: string | undefined,
) =>
	!Object.prototype.hasOwnProperty.call(table, property.key) &&
	(value === undefined || value.trim() === '' || value === missingKeyPlaceholder(property));

export const createVelocityTomlContent = ({
	content,
	root,
	values,
	advancedKeys,
	featuredKeySet,
	definition,
}: {
	/** The file as loaded; unchanged entries (and all comments) are kept from it. */
	content: string;
	root: TomlRoot;
	values: PropertyValues;
	advancedKeys: string[];
	featuredKeySet: Set<string>;
	definition: ManagedServerConfigFileDefinition;
}) => {
	const nextRoot: TomlRoot = { ...root };
	const existingServers = isRecord(nextRoot.servers) ? nextRoot.servers : {};
	// When the servers field is edited it's the whole list: a backend deleted
	// from it must not come back from the file.
	const editsServers = featuredKeySet.has('servers');
	const nextServers: TomlRoot = editsServers ? {} : { ...existingServers };

	for (const property of definition.featuredProperties) {
		const table = property.key === 'try' ? existingServers : root;
		if (property.key !== 'servers' && isUnsetMissingKey(property, table, values[property.key])) continue;

		if (property.editor === 'motd') {
			nextRoot[property.key] = getStoredMotdValue(
				values[property.key] ?? '',
				property.motdFormat ?? 'minimessage',
			);
			continue;
		}

		// Already blank in the file and not touched: keep it as written.
		if (values[property.key] === '' && table[property.key] === '') continue;

		const currentValue = values[property.key]?.trim() ?? '';

		if (property.type === 'number') {
			nextRoot[property.key] = Number.parseInt(parsePropertyNumber(property, currentValue), 10);
			continue;
		}

		if (property.type === 'boolean') {
			nextRoot[property.key] = currentValue.toLowerCase() === 'true';
			continue;
		}

		if (property.type === 'enum') {
			if (!property.options?.some((option) => option.value === currentValue)) {
				throw new Error(`${property.label} must be one of the supported options.`);
			}
			nextRoot[property.key] = currentValue;
			continue;
		}

		if (property.key === 'servers') {
			Object.assign(nextServers, parseJsonTextarea(property, currentValue));
			continue;
		}

		if (property.key === 'try') {
			nextServers.try = parseLineList(currentValue);
			continue;
		}

		nextRoot[property.key] = values[property.key] ?? '';
	}

	for (const key of advancedKeys) {
		if (featuredKeySet.has(key) || key === 'servers') continue;
		nextRoot[key] = parseTomlValue(key, root[key], values[key] ?? '');
	}

	if (editsServers && !('try' in nextServers) && 'try' in existingServers) {
		nextServers.try = existingServers.try;
	}

	// No [servers] table in the file and nothing to put in one: don't add it.
	if (root.servers !== undefined || Object.keys(nextServers).length > 0) {
		nextRoot.servers = nextServers;
	}
	return patchTomlText(content, nextRoot) ?? `${TOML.stringify(nextRoot as TOML.JsonMap).trimEnd()}\n`;
};
