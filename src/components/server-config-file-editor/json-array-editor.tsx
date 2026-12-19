import React from 'react';
import { ChevronLeft, ChevronRight, Plus, Trash } from 'lucide-react';

import { IpRevealToggle } from '@/components/blurred-ip';
import { usePendingSettings } from '@/components/pending-settings/pending-settings-context';
import { Button } from '@/components/ui/button';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import { resolvePlayerProfiles } from '@/lib/player-profiles-service';
import { cn } from '@/lib/utils';

import { readManagedConfigFile } from './file-operations';
import {
	applyResolvedProfiles,
	areJsonRowsEqual,
	buildNewJsonRowValues,
	createJsonRows,
	DEFAULT_OP_PERMISSION_LEVEL,
	detailJsonColumns,
	findRowsNeedingProfiles,
	inferJsonColumns,
	jsonRowsToRecords,
	mainJsonColumns,
	parseJsonRecordList,
	parseOpPermissionLevel,
	validateJsonRecords,
} from './json-config';
import { CheckboxCell, JsonTableRow } from './json-row';
import { EditorError, EditorHeader, LoadingFileContents, NetworkingDisclaimer } from './layout';
import type { JsonColumn, JsonRow, ServerConfigFileEditorProps } from './types';
import { useManagedConfigFile } from './use-managed-config-file';
import { makeRowId, sameStringRecord } from './utils';

const PAGE_SIZE = 10;

/** The server's op level for new ops, read once from server.properties (4 when unset or unreadable). */
const useOpPermissionLevel = (serverDirectory: string, enabled: boolean) => {
	const [level, setLevel] = React.useState(DEFAULT_OP_PERMISSION_LEVEL);
	React.useEffect(() => {
		if (!enabled || !serverDirectory.trim()) return;
		let cancelled = false;
		readManagedConfigFile(serverDirectory, 'server.properties')
			.then((result) => {
				if (!cancelled) setLevel(parseOpPermissionLevel(result.content));
			})
			.catch(() => {});
		return () => {
			cancelled = true;
		};
	}, [enabled, serverDirectory]);
	return level;
};

const ColumnHeader = ({ column, trailing }: { column: JsonColumn; trailing?: React.ReactNode }) => (
	<th scope='col' className={cn('px-2 py-2 font-medium whitespace-nowrap', column.widthClass)}>
		<span className='inline-flex items-center gap-1'>
			{column.tooltip ? (
				<Tooltip>
					<TooltipTrigger asChild>
						<span tabIndex={0} className='cursor-help underline decoration-dotted underline-offset-4'>
							{column.label}
						</span>
					</TooltipTrigger>
					<TooltipContent className='max-w-64'>{column.tooltip}</TooltipContent>
				</Tooltip>
			) : (
				column.label
			)}
			{trailing}
		</span>
	</th>
);

const JsonArrayConfigFileEditor: React.FC<ServerConfigFileEditorProps> = (props) => {
	const { definition, serverDirectory } = props;
	const fileName = definition.fileName.trim().toLowerCase();
	const isIpList = fileName === 'banned-ips.json';
	const opPermissionLevel = useOpPermissionLevel(serverDirectory, fileName === 'ops.json');
	const { isListRowPending } = usePendingSettings();

	const [columns, setColumns] = React.useState<JsonColumn[]>([]);
	const [rows, setRows] = React.useState<JsonRow[]>([]);
	const [originalRows, setOriginalRows] = React.useState<JsonRow[]>([]);
	const [isSelectionMode, setIsSelectionMode] = React.useState(false);
	const [selectedRowIds, setSelectedRowIds] = React.useState<string[]>([]);
	const [expandedRowIds, setExpandedRowIds] = React.useState<string[]>([]);
	const [rowErrors, setRowErrors] = React.useState<Record<string, string>>({});
	const [addedRowId, setAddedRowId] = React.useState<string | null>(null);
	// Off on every visit: the state lives in this page and resets when it unmounts.
	const [ipRevealed, setIpRevealed] = React.useState(false);
	const [currentPage, setCurrentPage] = React.useState(1);

	const isDirty = React.useMemo(() => !areJsonRowsEqual(rows, originalRows), [originalRows, rows]);
	const mainColumns = React.useMemo(() => mainJsonColumns(columns), [columns]);
	const detailColumns = React.useMemo(() => detailJsonColumns(columns), [columns]);
	const originalIds = React.useMemo(() => new Set(originalRows.map((row) => row.id)), [originalRows]);

	const { isLoading, isLocked, isPending, error, setError, reload } = useManagedConfigFile({
		...props,
		isDirty,
		applyContent: (content) => {
			const parsedRecords = parseJsonRecordList(content);
			const nextColumns = inferJsonColumns(parsedRecords, definition.fileName);
			const nextRows = createJsonRows(parsedRecords, nextColumns);

			setColumns(nextColumns);
			setRows(nextRows);
			setOriginalRows(nextRows);
			setSelectedRowIds([]);
			setExpandedRowIds([]);
			setRowErrors({});
			setAddedRowId(null);
			setIsSelectionMode(false);
			setCurrentPage(1);
		},
		buildContent: async () => {
			const originalById = new Map(originalRows.map((row) => [row.id, row.values]));
			let nextRows = rows;

			// Rows added or renamed by name get their UUID (and the name's canonical spelling).
			const { requests, missingName } = findRowsNeedingProfiles(definition.fileName, rows, originalById);
			const errors: Record<string, string> = {};
			for (const rowId of missingName) errors[rowId] = 'Enter a player name.';
			if (requests.length > 0) {
				const results = await resolvePlayerProfiles(
					serverDirectory,
					requests.map((request) => request.name),
				);
				const resolved = applyResolvedProfiles(rows, requests, results);
				nextRows = resolved.rows;
				Object.assign(errors, resolved.errors);
				setRows(nextRows);
			}
			const errorRowIds = Object.keys(errors);
			if (errorRowIds.length > 0) {
				setRowErrors(errors);
				const firstIndex = nextRows.findIndex((row) => errors[row.id] !== undefined);
				if (firstIndex >= 0) setCurrentPage(Math.floor(firstIndex / PAGE_SIZE) + 1);
				throw new Error(
					errorRowIds.length === 1
						? errors[errorRowIds[0]]
						: `${errorRowIds.length} rows need attention. Check the highlighted rows, then save again.`,
				);
			}

			const records = jsonRowsToRecords(nextRows, columns);
			validateJsonRecords(definition.fileName, records, (index) => {
				const original = originalById.get(nextRows[index].id);
				return !original || !sameStringRecord(original, nextRows[index].values);
			});
			return `${JSON.stringify(records, null, 2)}\n`;
		},
		resetValues: () => {
			setRows(originalRows);
			setSelectedRowIds([]);
			setRowErrors({});
			setAddedRowId(null);
			setIsSelectionMode(false);
			setCurrentPage(1);
		},
	});

	const totalPages = Math.max(1, Math.ceil(rows.length / PAGE_SIZE));
	React.useEffect(() => {
		setCurrentPage((page) => Math.min(page, totalPages));
	}, [totalPages]);

	const pageStart = (currentPage - 1) * PAGE_SIZE;
	const visibleRows = React.useMemo(() => rows.slice(pageStart, pageStart + PAGE_SIZE), [pageStart, rows]);

	const selectedRowIdSet = React.useMemo(() => new Set(selectedRowIds), [selectedRowIds]);
	const expandedRowIdSet = React.useMemo(() => new Set(expandedRowIds), [expandedRowIds]);
	const allVisibleSelected =
		visibleRows.length > 0 && visibleRows.every((row) => selectedRowIdSet.has(row.id));
	const selectedCount = selectedRowIds.length;
	const columnCount = mainColumns.length + (isSelectionMode ? 3 : 2);

	const updateRowValue = React.useCallback(
		(rowId: string, key: string, value: string) => {
			setRows((previous) =>
				previous.map((row) =>
					row.id === rowId ? { ...row, values: { ...row.values, [key]: value } } : row,
				),
			);
			setRowErrors((previous) => {
				if (previous[rowId] === undefined) return previous;
				const next = { ...previous };
				delete next[rowId];
				return next;
			});
			setError(null);
		},
		[setError],
	);

	const handleAddRow = React.useCallback(() => {
		const id = makeRowId();
		const values = buildNewJsonRowValues(definition.fileName, columns, { opPermissionLevel });
		setRows((previous) => {
			const nextRows = [...previous, { id, values }];
			setCurrentPage(Math.max(1, Math.ceil(nextRows.length / PAGE_SIZE)));
			return nextRows;
		});
		setAddedRowId(id);
		setError(null);
	}, [columns, definition.fileName, opPermissionLevel, setError]);

	const toggleRowSelection = React.useCallback((rowId: string, selected: boolean) => {
		setSelectedRowIds((previous) => {
			const next = new Set(previous);
			if (selected) {
				next.add(rowId);
			} else {
				next.delete(rowId);
			}
			return Array.from(next);
		});
	}, []);

	const toggleRowExpanded = React.useCallback((rowId: string, expanded: boolean) => {
		setExpandedRowIds((previous) =>
			expanded ? [...previous.filter((id) => id !== rowId), rowId] : previous.filter((id) => id !== rowId),
		);
	}, []);

	const toggleSelectionMode = React.useCallback(() => {
		setIsSelectionMode((previous) => {
			const next = !previous;
			if (!next) {
				setSelectedRowIds([]);
			}
			return next;
		});
	}, []);

	const toggleSelectVisibleRows = React.useCallback(
		(selected: boolean) => {
			setSelectedRowIds((previous) => {
				const next = new Set(previous);
				for (const row of visibleRows) {
					if (selected) {
						next.add(row.id);
					} else {
						next.delete(row.id);
					}
				}
				return Array.from(next);
			});
		},
		[visibleRows],
	);

	// The page clamp above keeps the view on the current page (or the new last one).
	const deleteRows = React.useCallback(
		(rowIds: string[], exitSelectionMode = false) => {
			const rowIdSet = new Set(rowIds);
			setRows((previous) => previous.filter((row) => !rowIdSet.has(row.id)));
			setSelectedRowIds((previous) => previous.filter((rowId) => !rowIdSet.has(rowId)));
			setRowErrors((previous) =>
				Object.fromEntries(Object.entries(previous).filter(([rowId]) => !rowIdSet.has(rowId))),
			);
			setError(null);
			if (exitSelectionMode) {
				setIsSelectionMode(false);
			}
		},
		[setError],
	);

	return (
		<div className='space-y-6'>
			<EditorHeader isDirty={isDirty} onReload={reload} disabled={isLocked} pending={isPending} />
			<NetworkingDisclaimer definition={definition} />
			<div className='space-y-4'>
				<div className='flex flex-wrap items-center justify-between gap-3'>
					<div className='flex flex-wrap items-center gap-2'>
						<Button type='button' variant='secondary' onClick={handleAddRow} disabled={isLocked}>
							<Plus />
							{isIpList ? 'Add IP' : 'Add player'}
						</Button>
						<Button
							type='button'
							variant='secondary'
							onClick={
								selectedCount > 0 && isSelectionMode
									? () => deleteRows(selectedRowIds, true)
									: toggleSelectionMode
							}
							disabled={isLocked}>
							<Trash />
							{isSelectionMode
								? selectedCount > 0
									? `Delete selected (${selectedCount})`
									: 'Cancel Mass remove'
								: 'Mass remove'}
						</Button>
					</div>
				</div>

				{isLoading ? (
					<LoadingFileContents />
				) : rows.length > 0 ? (
					<div className='space-y-3'>
						<div className='flex flex-wrap items-center justify-between gap-2 text-sm text-muted-foreground'>
							<span>
								Showing {Math.min(rows.length, pageStart + 1)}-{Math.min(rows.length, currentPage * PAGE_SIZE)}{' '}
								of {rows.length}
							</span>
							<div className='flex items-center gap-2'>
								<Button
									type='button'
									variant='secondary'
									size='sm'
									onClick={() => setCurrentPage((page) => Math.max(1, page - 1))}
									disabled={isLocked || currentPage <= 1}>
									<ChevronLeft />
									Previous
								</Button>
								<span className='min-w-24 text-center font-medium text-foreground'>
									Page {currentPage} of {totalPages}
								</span>
								<Button
									type='button'
									variant='secondary'
									size='sm'
									onClick={() => setCurrentPage((page) => Math.min(totalPages, page + 1))}
									disabled={isLocked || currentPage >= totalPages}>
									Next
									<ChevronRight />
								</Button>
							</div>
						</div>

						{/* Fixed layout: key columns only, the rest in the expandable row, so it never scrolls sideways. */}
						<div className='overflow-hidden rounded-lg border' data-testid='json-table'>
							<table className='w-full table-fixed text-sm'>
								<thead className='bg-secondary/50 text-left'>
									<tr>
										{isSelectionMode && (
											<th scope='col' className='w-11 py-2 pl-2'>
												<CheckboxCell
													checked={allVisibleSelected}
													onCheckedChange={toggleSelectVisibleRows}
													disabled={isLocked || visibleRows.length === 0}
													ariaLabel='Select all rows on this page'
												/>
											</th>
										)}
										<th scope='col' className='w-11 py-2 pl-1'>
											<span className='sr-only'>Details</span>
										</th>
										{mainColumns.map((column) => (
											<ColumnHeader
												key={column.key}
												column={column}
												trailing={
													isIpList && column.key === 'ip' ? (
														<IpRevealToggle revealed={ipRevealed} onRevealedChange={setIpRevealed} />
													) : undefined
												}
											/>
										))}
										<th scope='col' className='w-12 py-2 pr-2'>
											<span className='sr-only'>Actions</span>
										</th>
									</tr>
								</thead>
								<tbody>
									{visibleRows.map((row, visibleIndex) => (
										<JsonTableRow
											key={row.id}
											row={row}
											index={pageStart + visibleIndex}
											mainColumns={mainColumns}
											detailColumns={detailColumns}
											isSelectionMode={isSelectionMode}
											selected={selectedRowIdSet.has(row.id)}
											onSelectedChange={(selected) => toggleRowSelection(row.id, selected)}
											expanded={expandedRowIdSet.has(row.id)}
											onExpandedChange={(expanded) => toggleRowExpanded(row.id, expanded)}
											onChange={(key, value) => updateRowValue(row.id, key, value)}
											onRemove={() => deleteRows([row.id])}
											disabled={isLocked}
											error={rowErrors[row.id]}
											isNew={!originalIds.has(row.id)}
											pending={isListRowPending(fileName, row.values)}
											isIpList={isIpList}
											ipRevealed={ipRevealed}
											autoFocus={row.id === addedRowId}
											columnCount={columnCount}
										/>
									))}
								</tbody>
							</table>
						</div>
					</div>
				) : (
					<div className='rounded-lg border-2 border-dashed p-8 text-center text-sm text-muted-foreground'>
						This file is empty. Add the first record to begin.
					</div>
				)}
			</div>
			<EditorError message={error} />
		</div>
	);
};

export default JsonArrayConfigFileEditor;
