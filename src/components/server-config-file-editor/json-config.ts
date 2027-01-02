import type { ResolvedPlayerProfile } from '@/lib/player-profiles-service';

import { parsePropertiesMap } from './properties-config';
import type { JsonColumn, JsonColumnKind, JsonRecord, JsonRow, PropertyValues } from './types';
import { isRecord, makeRowId, prettifyKey, sameStringRecord, stringifyStructuredValue } from './utils';

const getJsonValueKind = (value: unknown): JsonColumnKind => {
	if (typeof value === 'number') return 'number';
	if (typeof value === 'boolean') return 'boolean';
	if (isRecord(value) || Array.isArray(value)) return 'json';
	return 'string';
};

const inferJsonColumnKind = (records: JsonRecord[], key: string): JsonColumnKind => {
	let resolvedKind: JsonColumnKind | null = null;

	for (const record of records) {
		if (!(key in record)) continue;

		const nextKind = getJsonValueKind(record[key]);
		if (!resolvedKind) {
			resolvedKind = nextKind;
			continue;
		}

		if (resolvedKind !== nextKind) {
			if (resolvedKind === 'json' || nextKind === 'json') return 'json';
			return 'string';
		}
	}

	return resolvedKind ?? 'string';
};

const UUID_COLUMN: JsonColumn = {
	key: 'uuid',
	label: 'UUID',
	kind: 'string',
	copyable: true,
	placeholder: 'Filled in from the name on save',
};

const NAME_COLUMN: JsonColumn = {
	key: 'name',
	label: 'Name',
	kind: 'string',
	placement: 'main',
	placeholder: 'Player name',
};

const BAN_DETAIL_COLUMNS: JsonColumn[] = [
	{ key: 'created', label: 'Created', kind: 'string' },
	{ key: 'source', label: 'Source', kind: 'string' },
	{ key: 'expires', label: 'Expires', kind: 'string', placement: 'main', mainOrder: 2, widthClass: 'w-28 @xl:w-40' },
	{ key: 'reason', label: 'Reason', kind: 'string', placement: 'main', mainOrder: 1 },
];

/** The keys each file is known to have, in the order the server writes them. */
const defaultJsonColumnsForFile = (fileName: string): JsonColumn[] => {
	switch (fileName.trim().toLowerCase()) {
		case 'ops.json':
			return [
				UUID_COLUMN,
				NAME_COLUMN,
				// Level 0 is an op who can't run any commands; 4 is the server default.
				{
					key: 'level',
					label: 'Level',
					kind: 'number',
					fixedKind: true,
					defaultValue: '4',
					placement: 'main',
					widthClass: 'w-20',
				},
				{
					key: 'bypassesPlayerLimit',
					label: 'Bypass limit',
					kind: 'boolean',
					fixedKind: true,
					placement: 'main',
					widthClass: 'w-28',
					tooltip: 'Bypasses the player limit: this op can join even when the server is full.',
				},
			];
		case 'whitelist.json':
			return [UUID_COLUMN, NAME_COLUMN];
		case 'banned-ips.json':
			return [
				{ key: 'ip', label: 'IP', kind: 'string', placement: 'main', placeholder: 'IP address' },
				...BAN_DETAIL_COLUMNS,
			];
		case 'banned-players.json':
			return [UUID_COLUMN, NAME_COLUMN, ...BAN_DETAIL_COLUMNS];
		default:
			return [];
	}
};

/** The columns shown in the table row, in display order. */
export const mainJsonColumns = (columns: JsonColumn[]) =>
	columns
		.map((column, index) => ({ column, index }))
		.filter(({ column }) => column.placement === 'main')
		.sort((left, right) => (left.column.mainOrder ?? 0) - (right.column.mainOrder ?? 0) || left.index - right.index)
		.map(({ column }) => column);

/** The columns shown in the expandable row. */
export const detailJsonColumns = (columns: JsonColumn[]) => columns.filter((column) => column.placement !== 'main');

export const parseJsonRecordList = (content: string) => {
	const parsed = JSON.parse(content) as unknown;
	if (!Array.isArray(parsed)) {
		throw new Error('JSON config files must contain an array of records.');
	}

	return parsed.map((entry, index) => {
		if (!isRecord(entry)) {
			throw new Error(`JSON record ${index + 1} must be an object.`);
		}

		return entry;
	});
};

export const inferJsonColumns = (records: JsonRecord[], fileName: string): JsonColumn[] => {
	const defaults = defaultJsonColumnsForFile(fileName);
	const defaultKeyOrder = defaults.map((column) => column.key);
	const defaultKeySet = new Set(defaultKeyOrder);
	const columns = new Map<string, JsonColumn>();

	for (const column of defaults) {
		columns.set(column.key, { ...column });
	}

	for (const record of records) {
		for (const [key, value] of Object.entries(record)) {
			const existing = columns.get(key);
			const kind = getJsonValueKind(value);

			if (existing) {
				if (existing.kind !== kind && !existing.fixedKind) {
					columns.set(key, { ...existing, kind: inferJsonColumnKind(records, key) });
				}
				continue;
			}

			columns.set(key, { key, label: prettifyKey(key), kind });
		}
	}

	const orderedKeys = [
		...defaultKeyOrder,
		...Array.from(columns.keys())
			.filter((key) => !defaultKeySet.has(key))
			.sort((left, right) => left.localeCompare(right)),
	];

	return orderedKeys
		.map((key) => columns.get(key))
		.filter((column): column is JsonColumn => Boolean(column));
};

/** Files whose entries the server identifies by UUID (it skips entries without a valid one). */
const UUID_KEYED_FILES = new Set(['ops.json', 'whitelist.json', 'banned-players.json']);
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const BAN_FILES = new Set(['banned-players.json', 'banned-ips.json']);

/** True for the files whose rows are players, added by name. */
export const isPlayerListFile = (fileName: string) => UUID_KEYED_FILES.has(fileName.trim().toLowerCase());

/** A permission level the game has: a whole number from 0 to 4. */
const isOpLevel = (value: unknown) => {
	const text = String(value ?? '').trim();
	const level = Number(text);
	return text !== '' && Number.isInteger(level) && level >= 0 && level <= 4;
};

/**
 * Throws when a row would be silently dropped by the server on load, or an op has a
 * level the game doesn't. `shouldCheck` limits it to what the user touched, so an
 * old hand-written entry doesn't block saving. `rowNumber` is the row's number on
 * screen. Rows added by name get their UUID before this runs
 * (see {@link findRowsNeedingProfiles}).
 */
export const validateJsonRecords = (
	fileName: string,
	records: JsonRecord[],
	shouldCheck: (index: number, key: 'uuid' | 'level') => boolean = () => true,
	rowNumber: (index: number) => number = (index) => index + 1,
) => {
	if (!isPlayerListFile(fileName)) return;
	const hasLevels = fileName.trim().toLowerCase() === 'ops.json';
	records.forEach((record, index) => {
		if (shouldCheck(index, 'uuid') && !UUID_PATTERN.test(String(record.uuid ?? '').trim())) {
			throw new Error(
				`Row ${rowNumber(index)} has an invalid UUID; the server ignores entries without a valid one. Clear it to look the player up by name.`,
			);
		}
		if (hasLevels && record.level !== undefined && shouldCheck(index, 'level') && !isOpLevel(record.level)) {
			const name = String(record.name ?? '').trim() || `row ${rowNumber(index)}`;
			throw new Error(`Level for ${name} must be a whole number from 0 to 4.`);
		}
	});
};

/** Formats a date the way the server writes `created` / `expires` (`2024-05-01 13:22:11 +0200`). */
export const formatMinecraftDate = (date: Date) => {
	const pad = (value: number) => String(Math.floor(Math.abs(value))).padStart(2, '0');
	const offset = -date.getTimezoneOffset();
	const sign = offset >= 0 ? '+' : '-';
	return (
		`${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ` +
		`${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())} ` +
		`${sign}${pad(offset / 60)}${pad(offset % 60)}`
	);
};

export const DEFAULT_OP_PERMISSION_LEVEL = 4;
export const DEFAULT_BAN_REASON = 'Banned by an operator.';

/** The server's `op-permission-level` (0–4) from server.properties text, else 4. */
export const parseOpPermissionLevel = (propertiesContent: string | null | undefined) => {
	const raw = propertiesContent ? parsePropertiesMap(propertiesContent).get('op-permission-level') : undefined;
	return isOpLevel(raw) ? Number(raw) : DEFAULT_OP_PERMISSION_LEVEL;
};

/** The values a new row starts with: ops get the server's op level, bans the vanilla ban fields. */
export const buildNewJsonRowValues = (
	fileName: string,
	columns: JsonColumn[],
	{ opPermissionLevel = DEFAULT_OP_PERMISSION_LEVEL, now = new Date() }: { opPermissionLevel?: number; now?: Date } = {},
): PropertyValues => {
	const values: PropertyValues = {};
	for (const column of columns) {
		values[column.key] = jsonColumnDefaultValue(column);
	}
	const file = fileName.trim().toLowerCase();
	if (file === 'ops.json') {
		values.level = String(opPermissionLevel);
		values.bypassesPlayerLimit = 'false';
	}
	if (BAN_FILES.has(file)) {
		values.created = formatMinecraftDate(now);
		values.source = 'mserve';
		values.expires = 'forever';
		values.reason = DEFAULT_BAN_REASON;
	}
	return values;
};

export type PlayerProfileRequest = { rowId: string; name: string };

/**
 * Rows the user added or changed that need a UUID looked up by name: the UUID is
 * blank, or the name changed while the UUID still belongs to the old name. A row
 * with neither a name nor a UUID is reported as `missingName`.
 */
export const findRowsNeedingProfiles = (
	fileName: string,
	rows: JsonRow[],
	originalById: Map<string, PropertyValues>,
) => {
	const requests: PlayerProfileRequest[] = [];
	const missingName: string[] = [];
	if (!isPlayerListFile(fileName)) return { requests, missingName };

	for (const row of rows) {
		const original = originalById.get(row.id);
		if (original && sameStringRecord(original, row.values)) continue;
		const name = (row.values.name ?? '').trim();
		const uuid = (row.values.uuid ?? '').trim();
		const renamed =
			original !== undefined &&
			name !== (original.name ?? '').trim() &&
			uuid !== '' &&
			uuid === (original.uuid ?? '').trim();
		if (uuid && !renamed) continue;
		if (!name) {
			if (!uuid) missingName.push(row.id);
			continue;
		}
		requests.push({ rowId: row.id, name });
	}
	return { requests, missingName };
};

/**
 * Fills each requested row with the canonical name + UUID, and collects a
 * message per row that could not be resolved.
 */
export const applyResolvedProfiles = (
	rows: JsonRow[],
	requests: PlayerProfileRequest[],
	results: ResolvedPlayerProfile[],
) => {
	const errors: Record<string, string> = {};
	const byRowId = new Map<string, ResolvedPlayerProfile>();
	requests.forEach((request, index) => {
		const result = results[index];
		if (result?.status === 'found' && result.uuid) {
			byRowId.set(request.rowId, result);
		} else {
			errors[request.rowId] = result?.error ?? `No Minecraft account named ${request.name}.`;
		}
	});
	const nextRows = rows.map((row) => {
		const found = byRowId.get(row.id);
		if (!found) return row;
		return {
			...row,
			values: { ...row.values, name: found.name ?? row.values.name ?? '', uuid: found.uuid ?? '' },
		};
	});
	return { rows: nextRows, errors };
};

export const jsonColumnDefaultValue = (column: Pick<JsonColumn, 'kind' | 'defaultValue'>) => {
	if (column.defaultValue !== undefined) return column.defaultValue;
	switch (column.kind) {
		case 'number':
			return '0';
		case 'boolean':
			return 'false';
		case 'json':
			return '{}';
		default:
			return '';
	}
};

const stringifyJsonRow = (record: JsonRecord, columns: JsonColumn[]) => {
	const values: PropertyValues = {};
	for (const column of columns) {
		values[column.key] = stringifyStructuredValue(record[column.key]) || jsonColumnDefaultValue(column);
	}

	for (const [key, value] of Object.entries(record)) {
		if (values[key] !== undefined) continue;
		values[key] = stringifyStructuredValue(value);
	}

	return values;
};

/**
 * Text a fixed-kind column can't read, such as a hand-written `"level": "abc"`.
 * It is written back as it was rather than turned into another value. A blank
 * cell is not kept: a cleared number has to be refused.
 */
const isUnreadableText = (kind: JsonColumnKind, value: string) => {
	const text = value.trim().toLowerCase();
	if (!text) return false;
	if (kind === 'number') return !Number.isFinite(Number(text));
	return kind === 'boolean' && text !== 'true' && text !== 'false';
};

const parseJsonCellValue = (kind: JsonColumnKind, value: string, fieldName: string) => {
	switch (kind) {
		case 'number': {
			const trimmed = value.trim();
			const parsed = Number(trimmed);
			// Number('') is 0, so a cleared cell has to be caught separately. A loaded
			// number cell is never blank (it shows the column's default).
			if (!trimmed || !Number.isFinite(parsed)) {
				throw new Error(`${fieldName} must be a number.`);
			}
			return parsed;
		}
		case 'boolean':
			return value.trim().toLowerCase() === 'true';
		case 'json': {
			const trimmed = value.trim();
			if (!trimmed) return {};
			return JSON.parse(trimmed) as unknown;
		}
		default:
			return value;
	}
};

export const createJsonRows = (records: JsonRecord[], columns: JsonColumn[]): JsonRow[] =>
	records.map((record) => ({
		id: makeRowId(),
		values: stringifyJsonRow(record, columns),
	}));

/** A row with no player or IP in it yet (a new row before anything is typed). */
export const isBlankJsonRow = (row: JsonRow) =>
	!['name', 'uuid', 'ip'].some((key) => (row.values[key] ?? '').trim().length > 0);

export const areJsonRowsEqual = (left: JsonRow[], right: JsonRow[]) => {
	if (left.length !== right.length) return false;

	for (let index = 0; index < left.length; index += 1) {
		if (!sameStringRecord(left[index].values, right[index].values)) return false;
	}

	return true;
};

export const jsonRowsToRecords = (
	rows: JsonRow[],
	columns: JsonColumn[],
	rowNumber: (index: number) => number = (index) => index + 1,
) => {
	const columnKeys = new Set(columns.map((column) => column.key));

	return rows.map((row, index) => {
		const record: JsonRecord = {};
		const rowName = row.values.name?.trim() || `row ${rowNumber(index)}`;

		for (const column of columns) {
			const value = row.values[column.key] ?? '';
			record[column.key] =
				column.fixedKind && isUnreadableText(column.kind, value)
					? value
					: parseJsonCellValue(column.kind, value, `${column.label} for ${rowName}`);
		}

		for (const [key, value] of Object.entries(row.values)) {
			if (columnKeys.has(key)) continue;
			record[key] = value;
		}

		return record;
	});
};
