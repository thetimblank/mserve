import React from 'react';
import { HardDrive, Link, Link2, Link2Off, Trash, Upload } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@/components/ui/card';
import OpenFolderButton from '@/components/open-folder-button';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
	AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { Tooltip, TooltipContent, TooltipTrigger } from '../ui/tooltip';
import { formatBytes } from '@/lib/utils';
import type { Item, ItemType } from './types';

const getItemPath = (serverDirectory: string, itemType: ItemType, item: Item) => {
	// The scan reports the real path of worlds and datapacks, whose active
	// folders follow the server's world container and `level-name`.
	if (item.path) return item.path;

	const base = serverDirectory.replace(/[/\\]+$/, '');
	// `/` works on every OS: the backend maps it to the native separator.
	const join = (...parts: string[]) => [base, ...parts].join('/');

	if (itemType === 'plugin') {
		return item.activated ? join('plugins', item.file) : join('inactive', 'plugins', item.file);
	}
	if (itemType === 'mod') {
		return item.activated ? join('mods', item.file) : join('inactive', 'mods', item.file);
	}
	if (itemType === 'world') {
		return item.activated ? join(item.file) : join('inactive', 'worlds', item.file);
	}
	return item.activated ? join('world', 'datapacks', item.file) : join('inactive', 'datapacks', item.file);
};

/**
 * A world in a subfolder (`maps/survival`) is listed by that path.
 * Moving it aside would lose where it belongs, so it can't be deactivated.
 */
const isNestedWorld = (type: ItemType, item: Item) => type === 'world' && item.file.includes('/');

type ServerItemCardProps = {
	type: ItemType;
	item: Item;
	serverDirectory: string;
	disabled?: boolean;
	isBusy: boolean;
	onToggleActive: (item: Item) => void;
	onExport: (item: Item) => void;
	/** Name of the folder an export lands in, shown on the Export button. */
	exportFolderName: string;
	onUninstall: (item: Item) => void;
	onDelete: (item: Item) => void;
};

/** One plugin, mod, world or datapack, with its actions. */
export const ServerItemCard: React.FC<ServerItemCardProps> = ({
	type,
	item,
	serverDirectory,
	disabled,
	isBusy,
	onToggleActive,
	onExport,
	exportFolderName,
	onUninstall,
	onDelete,
}) => (
	<Card>
		<CardHeader className='border-b-2 border-b-border'>
			<CardTitle>{item.name ?? item.file}</CardTitle>
			<CardDescription className='flex gap-6'>
				{item.activated ? (
					<div className='flex items-center font-bold lg:text-lg gap-2 text-green-500'>
						<Link2 className='size-5' />
						Active
					</div>
				) : (
					<div className='flex items-center font-bold lg:text-lg gap-2 text-red-400'>
						<Link2Off className='size-5' />
						Inactive
					</div>
				)}

				{typeof item.size === 'number' && (
					<Tooltip>
						<TooltipTrigger>
							<div className='flex items-center lg:text-lg gap-2'>
								<HardDrive className='size-4' />
								{formatBytes(item.size)}
							</div>
						</TooltipTrigger>
						<TooltipContent>
							<p className='font-bold'>Size on disk</p>
						</TooltipContent>
					</Tooltip>
				)}
				{item.url && (
					<div className='flex items-center lg:text-lg gap-2'>
						<Link className='size-4' />
						{item.url}
					</div>
				)}
				{isNestedWorld(type, item) && <p>In a subfolder, so it can't be deactivated.</p>}
				{item.notBackedUp && (
					<p className='font-bold text-amber-600 dark:text-amber-400'>Never included in backups</p>
				)}
			</CardDescription>
		</CardHeader>
		<CardContent className='flex gap-2'>
			<OpenFolderButton
				targetPath={getItemPath(serverDirectory, type, item)}
				disabled={isBusy}
			/>
			{type === 'world' && (
				<Button
					variant='secondary'
					disabled={disabled || isBusy}
					onClick={() => onExport(item)}>
					<Upload />
					Export to {exportFolderName}
				</Button>
			)}
			{isNestedWorld(type, item) ? null : item.activated ? (
				<AlertDialog>
					<AlertDialogTrigger asChild>
						<Button variant='secondary' disabled={disabled || isBusy}>
							<Link2Off />
							Deactivate
						</Button>
					</AlertDialogTrigger>
					<AlertDialogContent>
						<AlertDialogHeader>
							<AlertDialogTitle>Are you sure?</AlertDialogTitle>
							<AlertDialogDescription>
								Deactivating this {type} will temporarily move it to another
								directory so it is not loaded when the server runs until it is
								reactivated. <br /> Deactivating this may cause unwanted behavior.
								{(type === 'plugin' || type === 'mod') &&
									` ${type === 'plugin' ? 'Plugins' : 'Mods'} that rely on this ${type} may break.`}
								{type === 'datapack' &&
									' Datapacks may regenerate new or features might stop working.'}
								{type === 'world' &&
									' Worlds may regnerate new or other unwanted effects may occur.'}
							</AlertDialogDescription>
						</AlertDialogHeader>
						<AlertDialogFooter>
							<AlertDialogCancel>Cancel</AlertDialogCancel>
							<AlertDialogAction
								className='capitalize'
								onClick={() => onToggleActive(item)}>
								Deactivate {type}
							</AlertDialogAction>
						</AlertDialogFooter>
					</AlertDialogContent>
				</AlertDialog>
			) : (
				<Button
					onClick={() => onToggleActive(item)}
					variant='secondary'
					disabled={disabled || isBusy}>
					<Link2 />
					Activate
				</Button>
			)}
			{(type === 'plugin' || type === 'mod') && (
				<AlertDialog>
					<AlertDialogTrigger asChild>
						<Button
							variant='destructive-secondary'
							disabled={disabled || isBusy}>
							<Trash />
							Uninstall
						</Button>
					</AlertDialogTrigger>
					<AlertDialogContent>
						<AlertDialogHeader>
							<AlertDialogTitle>Are you sure?</AlertDialogTitle>
							<AlertDialogDescription>
								This will move the {type} to the recycling bin.
							</AlertDialogDescription>
						</AlertDialogHeader>
						<AlertDialogFooter>
							<AlertDialogCancel>Cancel</AlertDialogCancel>
							<AlertDialogAction
								className='capitalize'
								variant='destructive-secondary'
								onClick={() => onUninstall(item)}>
								Uninstall {type}
							</AlertDialogAction>
						</AlertDialogFooter>
					</AlertDialogContent>
				</AlertDialog>
			)}
			{(type === 'world' || type === 'datapack') && (
				<AlertDialog>
					<AlertDialogTrigger asChild>
						<Button
							variant='destructive-secondary'
							disabled={disabled || isBusy}>
							<Trash />
							Delete
						</Button>
					</AlertDialogTrigger>
					<AlertDialogContent>
						<AlertDialogHeader>
							<AlertDialogTitle>Are you sure?</AlertDialogTitle>
							<AlertDialogDescription>
								This will move the {type} to the recycling bin.
							</AlertDialogDescription>
						</AlertDialogHeader>
						<AlertDialogFooter>
							<AlertDialogCancel>Cancel</AlertDialogCancel>
							<AlertDialogAction
								variant='destructive-secondary'
								className='capitalize'
								onClick={() => onDelete(item)}>
								Delete {type}
							</AlertDialogAction>
						</AlertDialogFooter>
					</AlertDialogContent>
				</AlertDialog>
			)}
		</CardContent>
	</Card>
);
