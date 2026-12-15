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

/** The table `property` lives in: the root, or its `[table]` (empty when the file has none). */
const getPropertyTable = (root: TomlRoot, property: ManagedConfigPropertyDefinition): TomlRoot => {
	if (!property.table) return root;
	const table = root[property.table];
	return isRecord(table) ? table : {};
};

export const parseVelocityEditorState = (
	content: string,
	definition: ManagedServerConfigFileDefinition,
) => {
	const parsedRoot = TOML.parse(content) as TomlRoot;
	const featuredKeySet = new Set(definition.featuredProperties.map((property) => property.key));
	const nextValues: PropertyValues = {};

	// A field that edits a whole table leaves out the keys that have their own field.
	const wholeTables: TomlRoot = { ...parsedRoot };
	for (const { key, table } of definition.featuredProperties) {
		const current = table ? wholeTables[table] : undefined;
		if (!table || !isRecord(current)) continue;
		const rest = { ...current };
		delete rest[key];
		wholeTables[table] = rest;
	}

	for (const property of definition.featuredProperties) {
		const value = (property.table ? getPropertyTable(parsedRoot, property) : wholeTables)[property.key];

		if (property.editor === 'motd') {
			nextValues[property.key] = getEditableMotdValue(
				String(value ?? defaultValueToString(property.defaultValue)),
				property.motdFormat ?? 'minimessage',
			);
			continue;
		}

		nextValues[property.key] = createPropertyValues([property], { [property.key]: value })[property.key];
	}

	for (const key of Object.keys(parsedRoot)) {
		if (key === 'servers' || featuredKeySet.has(key)) continue;
		nextValues[key] = stringifyStructuredValue(wholeTables[key]);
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
	const setFeaturedValue = (property: ManagedConfigPropertyDefinition, value: unknown) => {
		if (property.table) {
			nextRoot[property.table] = { ...getPropertyTable(nextRoot, property), [property.key]: value };
		} else {
			nextRoot[property.key] = value;
		}
	};

	// Whole tables go first: a backend deleted from the servers field must not
	// come back from the file, and keys with their own field are then put back in.
	for (const property of definition.featuredProperties) {
		if (property.type !== 'map') continue;
		const table = parseJsonTextarea(property, values[property.key] ?? '');
		// Not in the file and nothing to put in it: don't add it.
		if (root[property.key] === undefined && Object.keys(table).length === 0) continue;
		setFeaturedValue(property, table);
	}

	for (const key of advancedKeys) {
		if (featuredKeySet.has(key) || key === 'servers') continue;
		nextRoot[key] = parseTomlValue(key, root[key], values[key] ?? '');
	}

	for (const property of definition.featuredProperties) {
		if (property.type === 'map') continue;
		const table = getPropertyTable(root, property);
		if (isUnsetMissingKey(property, table, values[property.key])) continue;

		if (property.editor === 'motd') {
			setFeaturedValue(
				property,
				getStoredMotdValue(values[property.key] ?? '', property.motdFormat ?? 'minimessage'),
			);
			continue;
		}

		// Already blank in the file and not touched: keep it as written.
		if (values[property.key] === '' && table[property.key] === '') {
			setFeaturedValue(property, '');
			continue;
		}

		const currentValue = values[property.key]?.trim() ?? '';

		if (property.type === 'number') {
			setFeaturedValue(property, Number.parseInt(parsePropertyNumber(property, currentValue), 10));
			continue;
		}

		if (property.type === 'boolean') {
			setFeaturedValue(property, currentValue.toLowerCase() === 'true');
			continue;
		}

		if (property.type === 'enum') {
			if (!property.options?.some((option) => option.value === currentValue)) {
				throw new Error(`${property.label} must be one of the supported options.`);
			}
			setFeaturedValue(property, currentValue);
			continue;
		}

		if (property.type === 'list') {
			setFeaturedValue(property, parseLineList(currentValue));
			continue;
		}

		setFeaturedValue(property, values[property.key] ?? '');
	}

	return patchTomlText(content, nextRoot) ?? `${TOML.stringify(nextRoot as TOML.JsonMap).trimEnd()}\n`;
};
