import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { FileUp, PackageSearch } from 'lucide-react';
import EmptyState from '@/components/empty-state';
import { FilterBar, type FilterBarFilter } from '@/components/filter-bar';
import {
	DEFAULT_SERVER_ITEM_QUERY,
	filterServerItems,
	type ServerItemQuery,
	type ServerItemSort,
	type ServerItemSourceFilter,
	type ServerItemStatusFilter,
} from '@/lib/server-item-filters';
import clsx from 'clsx';
import { toast } from 'sonner';
import { m } from 'motion/react';
import { getErrorMessage } from '@/lib/utils';
import { ReplaceWorldsDialog } from './server-item-list/replace-worlds-dialog';
import { ServerItemCard } from './server-item-list/server-item-card';
import type { Item, ItemType } from './server-item-list/types';
import { useServerItemUpload } from './server-item-list/use-server-item-upload';

type ServerItemListProps = {
	type: ItemType;
	icon: React.ReactNode;
	serverDirectory: string;
	title: string;
	description?: string;
	searchPlaceholder: string;
	emptyLabel: string;
	items: Item[];
	onChanged?: () => Promise<void> | void;
	disabled?: boolean;
	/** Opens the Modrinth browser. When set, a "Find on Modrinth" card sits next to the upload card. */
	onFindOnModrinth?: () => void;
	onDeleteItem?: (item: Item, type: ItemType) => Promise<void> | void;
	onUninstallItem?: (item: Item, type: ItemType) => Promise<void> | void;
	onExportItem?: (item: Item, type: ItemType) => Promise<void> | void;
};

const STATUS_OPTIONS = [
	{ value: 'active', label: 'Active' },
	{ value: 'inactive', label: 'Inactive' },
] as const satisfies readonly { value: ServerItemStatusFilter; label: string }[];

const SOURCE_OPTIONS = [
	{ value: 'modrinth', label: 'Modrinth' },
	{ value: 'manual', label: 'Added manually' },
] as const satisfies readonly { value: ServerItemSourceFilter; label: string }[];

const SORT_OPTIONS = [
	{ value: 'name', label: 'Name' },
	{ value: 'size', label: 'Size' },
	{ value: 'recent', label: 'Recently added' },
] as const satisfies readonly { value: ServerItemSort; label: string }[];

/** Shared look of the upload and "Find on Modrinth" cards, so the pair matches. */
const ACTION_CARD_CLASS =
	'flex min-h-32 cursor-pointer select-none flex-col items-center justify-center gap-1 rounded-md border-2 p-4 text-center text-sm font-bold transition-colors hover:border-accent/30 hover:bg-accent/30 focus-visible:outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:pointer-events-none disabled:opacity-50 [&_svg]:mb-1 [&_svg]:size-6 [&_svg]:text-muted-foreground';

const ServerItemList: React.FC<ServerItemListProps> = ({
	type,
	serverDirectory,
	icon,
	title,
	description,
	searchPlaceholder,
	emptyLabel,
	items,
	onChanged,
	disabled,
	onFindOnModrinth,
	onDeleteItem,
	onUninstallItem,
	onExportItem,
}) => {
	const [query, setQuery] = React.useState<ServerItemQuery>(DEFAULT_SERVER_ITEM_QUERY);
	const [busyFile, setBusyFile] = React.useState<string | null>(null);
	const filtered = React.useMemo(() => filterServerItems(items, query), [items, query]);
	const updateQuery = (patch: Partial<ServerItemQuery>) => setQuery((current) => ({ ...current, ...patch }));
	const pluralLabel = title.toLowerCase();
	const isSearchOnly = query.status === null && query.source === null;

	const filters: FilterBarFilter[] = [
		{
			id: 'status',
			label: 'Status',
			type: 'single',
			options: STATUS_OPTIONS,
			value: query.status,
			onValueChange: (status: ServerItemStatusFilter | null) => updateQuery({ status }),
		},
	];
	// Worlds aren't installed from a catalog, so they have no source to filter by.
	if (type !== 'world') {
		filters.push({
			id: 'source',
			label: 'Source',
			type: 'single',
			options: SOURCE_OPTIONS,
			value: query.source,
			onValueChange: (source: ServerItemSourceFilter | null) => updateQuery({ source }),
		});
	}

	const handleToggleActive = async (item: Item) => {
		if (disabled || busyFile) return;
		setBusyFile(item.file);
		try {
			await invoke('set_server_item_active', {
				payload: {
					directory: serverDirectory,
					itemType: type,
					file: item.file,
					activate: !item.activated,
				},
			});
			await onChanged?.();
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to update item.');
			toast.error(message);
		} finally {
			setBusyFile(null);
		}
	};

	const handleDelete = async (item: Item) => {
		if (disabled || busyFile) return;
		setBusyFile(item.file);
		try {
			if (onDeleteItem) {
				await onDeleteItem(item, type);
			} else {
				await invoke('delete_server_item', {
					payload: {
						directory: serverDirectory,
						itemType: type,
						file: item.file,
					},
				});
				await onChanged?.();
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to delete item.');
			toast.error(message);
		} finally {
			setBusyFile(null);
		}
	};

	const handleUninstall = async (item: Item) => {
		if (disabled || busyFile) return;
		setBusyFile(item.file);
		try {
			if (onUninstallItem) {
				await onUninstallItem(item, type);
			} else {
				await invoke('uninstall_server_item', {
					payload: {
						directory: serverDirectory,
						itemType: type,
						file: item.file,
					},
				});
				await onChanged?.();
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to uninstall item.');
			toast.error(message);
		} finally {
			setBusyFile(null);
		}
	};

	const handleExport = async (item: Item) => {
		if (disabled || busyFile) return;
		setBusyFile(item.file);

		try {
			// Hold the busy lock until the export finishes.
			await toast
				.promise(
					(async () => {
						if (onExportItem) {
							await onExportItem(item, type);
						} else {
							await invoke<{ path: string }>('export_server_world', {
								payload: {
									directory: serverDirectory,
									itemType: type,
									file: item.file,
								},
							});
						}
						return { name: item.file };
					})(),
					{
						loading: 'Loading...',
						success: (data) => `${data.name} has been exported to your downloads!`,
						error: (err) => getErrorMessage(err, 'Failed to export item.'),
					},
				)
				.unwrap();
		} catch {
			// Already surfaced by the toast.
		} finally {
			setBusyFile(null);
		}
	};

	const { isDragging, dropZoneRef, replacePrompt, settleReplacePrompt, handleAddItem } = useServerItemUpload({
		type,
		serverDirectory,
		disabled,
		busyFile,
		setBusyFile,
		onChanged,
	});

	return (
		<div className='flex flex-col gap-3 min-h-100'>
			<div className='flex flex-col gap-1 min-h-10'>
				<div className='flex items-center gap-2'>
					{icon}
					<p className='text-2xl font-bold'>{title}</p>
				</div>
				{description && <p className='text-muted-foreground'>{description}</p>}
			</div>

			<div className={clsx('grid gap-3', onFindOnModrinth && 'sm:grid-cols-2')}>
				<button
					type='button'
					ref={dropZoneRef}
					onClick={handleAddItem}
					disabled={disabled || busyFile === '__upload__'}
					className={clsx(
						ACTION_CARD_CLASS,
						isDragging ? 'border-accent border-solid bg-accent/30' : 'border-border border-dashed',
					)}>
					<FileUp />
					{isDragging ? (
						<span className='block'>Drop to upload {pluralLabel}!</span>
					) : (
						<>
							<span className='block'>
								Drop files <span className='mx-2 text-muted-foreground'>OR</span> Click Here
							</span>
							<span className='block text-muted-foreground'>to upload {pluralLabel}.</span>
						</>
					)}
				</button>
				{onFindOnModrinth && (
					<button
						type='button'
						onClick={onFindOnModrinth}
						disabled={disabled}
						className={clsx(ACTION_CARD_CLASS, 'border-border')}>
						<PackageSearch />
						<span className='block'>Find on Modrinth</span>
						<span className='block text-muted-foreground'>Search for {pluralLabel} and install them here.</span>
					</button>
				)}
			</div>

			{items.length > 0 && (
				<FilterBar
					className='mt-2'
					search={{
						value: query.search,
						onValueChange: (search) => updateQuery({ search }),
						placeholder: searchPlaceholder,
					}}
					filters={filters}
					sort={{
						options: SORT_OPTIONS,
						value: query.sort,
						onValueChange: (sort: ServerItemSort) => updateQuery({ sort }),
					}}
				/>
			)}

			<div className='flex flex-col gap-3'>
				{filtered.length > 0 &&
					filtered.map((item, i) => (
						<m.div
							key={item.file}
							initial={{ height: 0, opacity: 0 }}
							animate={{ height: 'auto', opacity: 1 }}
							transition={{ type: 'spring', duration: 0.3, bounce: 0, delay: i * 0.05 }}>
							<ServerItemCard
								type={type}
								item={item}
								serverDirectory={serverDirectory}
								disabled={disabled}
								isBusy={busyFile === item.file}
								onToggleActive={handleToggleActive}
								onExport={handleExport}
								onUninstall={handleUninstall}
								onDelete={handleDelete}
							/>
						</m.div>
					))}
			</div>

			<ReplaceWorldsDialog prompt={replacePrompt} onSettle={settleReplacePrompt} />

			{items.length === 0 ? (
				<EmptyState
					icon={icon}
					title={emptyLabel}
					description={
						disabled
							? undefined
							: onFindOnModrinth
								? `Find ${pluralLabel} on Modrinth, or drop files into the upload box above.`
								: 'Drop files into the upload box above, or click it to pick them.'
					}
					action={
						onFindOnModrinth
							? { label: 'Find on Modrinth', icon: PackageSearch, onClick: onFindOnModrinth, disabled }
							: undefined
					}
				/>
			) : (
				filtered.length === 0 && (
					<EmptyState
						variant='no-results'
						title='No matches'
						description={
							isSearchOnly
								? `Nothing here matches "${query.search.trim()}".`
								: `No ${pluralLabel} match these filters.`
						}
						clearSearchLabel={isSearchOnly ? 'Clear search' : 'Clear filters'}
						onClearSearch={() => setQuery((current) => ({ ...DEFAULT_SERVER_ITEM_QUERY, sort: current.sort }))}
					/>
				)
			)}
		</div>
	);
};

export default ServerItemList;
