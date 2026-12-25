/** The backends as cards. Their order is the try order; drag or use the keyboard to change it. */
import React from 'react';
import { Link } from 'react-router-dom';
import {
	closestCenter,
	DndContext,
	KeyboardSensor,
	PointerSensor,
	useSensor,
	useSensors,
	type DragEndEvent,
} from '@dnd-kit/core';
import {
	arrayMove,
	SortableContext,
	sortableKeyboardCoordinates,
	useSortable,
	verticalListSortingStrategy,
} from '@dnd-kit/sortable';
import { restrictToVerticalAxis } from '@dnd-kit/modifiers';
import { CSS } from '@dnd-kit/utilities';
import { ArrowUpRight, CircleCheck, GripVertical, Moon, OctagonX, RotateCcw, Trash, Users } from 'lucide-react';

import { Metric } from '@/components/metric';
import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { StatusDot } from '@/components/server-status-dot';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import {
	canRestartStatus,
	canStartStatus,
	canStopStatus,
	startActionLabel,
	stopActionLabel,
} from '@/data/servers';
import { useServerControls } from '@/hooks/use-server-controls';
import { getProviderDisplayName } from '@/lib/server-provider';
import { cn } from '@/lib/utils';
import { getPlayersLabel, type NetworkMemberRow } from '../network-members';

type CardProps = {
	row: NetworkMemberRow;
	pending: boolean;
	/** The try switch is fixed: BungeeCord needs one server to send players to. */
	tryLocked: boolean;
	onInTryChange: (inTry: boolean) => void;
	onRemove: () => void;
};

const MemberCard: React.FC<CardProps> = ({ row, pending, tryLocked, onInTryChange, onRemove }) => {
	const { server, member, tryPosition } = row;
	const controls = useServerControls(server);
	const { status } = server;
	const version = server.provider.minecraft_version;
	const { attributes, listeners, setNodeRef, setActivatorNodeRef, transform, transition, isDragging } =
		useSortable({ id: server.id });
	const tryId = `network-try-${server.id}`;

	return (
		<li
			ref={setNodeRef}
			style={{ transform: CSS.Translate.toString(transform), transition }}
			className={cn(
				'flex flex-wrap items-center gap-x-5 gap-y-3 rounded-xl border-2 bg-card p-4',
				isDragging && 'relative z-10 shadow-lg',
			)}>
			<div className='flex items-center gap-3'>
				<button
					ref={setActivatorNodeRef}
					type='button'
					className='cursor-grab touch-none rounded-md p-1 text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50 active:cursor-grabbing'
					aria-label={`Reorder ${server.name}`}
					{...attributes}
					{...listeners}>
					<GripVertical className='size-5' />
				</button>
				<span
					className={cn(
						'flex size-8 shrink-0 items-center justify-center rounded-lg text-sm font-bold',
						tryPosition === null ? 'bg-muted text-muted-foreground' : 'bg-primary/10 text-primary',
					)}
					title={tryPosition === null ? 'Not in the try list' : `Tried ${tryPosition}. in this order`}>
					{tryPosition ?? '–'}
				</span>
			</div>

			<div className='min-w-0 flex-1 basis-40'>
				<p className='truncate font-bold leading-tight'>{server.name}</p>
				<p className='truncate text-xs text-muted-foreground'>
					{getProviderDisplayName(server.provider.name)}
					{version ? ` · ${version}` : ''}
				</p>
				<PendingBadge show={pending} className='mt-1' />
			</div>

			<div className='flex w-24 flex-col gap-1'>
				<StatusDot status={status} />
				<span className='text-xs text-muted-foreground'>
					<Metric icon={Users} value={getPlayersLabel(server)} />
				</span>
			</div>

			<span className='rounded-md bg-muted px-2 py-0.5 font-mono text-xs'>
				{member.host}:{member.port}
			</span>

			<label
				htmlFor={tryId}
				className='flex cursor-pointer items-center gap-2 text-xs text-muted-foreground'
				title={
					tryLocked
						? 'BungeeCord needs at least one server to send joining players to.'
						: 'Players join a server in the try list, in card order.'
				}>
				<Checkbox
					id={tryId}
					checked={member.inTry}
					disabled={tryLocked}
					onCheckedChange={(value) => onInTryChange(value === true)}
				/>
				In try list
			</label>

			<div className='ml-auto flex items-center gap-2'>
				<Button variant='secondary' asChild>
					<Link to={`/servers/${encodeURIComponent(server.id)}`}>
						<ArrowUpRight /> Open
					</Link>
				</Button>
				{pending && canRestartStatus(status) && (
					<Button variant='secondary' onClick={controls.restart} disabled={controls.isBusy}>
						<RotateCcw /> Restart
					</Button>
				)}
				{canStopStatus(status) ? (
					<Button variant='secondary' onClick={controls.stop} disabled={controls.isBusy}>
						<OctagonX /> {stopActionLabel(status)}
					</Button>
				) : canStartStatus(status) ? (
					<Button variant='secondary' onClick={controls.start} disabled={controls.isBusy}>
						{status === 'sleeping' ? <Moon /> : <CircleCheck />} {startActionLabel(status)}
					</Button>
				) : null}
				<Button
					variant='destructive-secondary'
					size='icon'
					aria-label={`Remove ${server.name} from the network`}
					title='Remove from the network'
					onClick={onRemove}>
					<Trash />
				</Button>
			</div>
		</li>
	);
};

type Props = {
	rows: NetworkMemberRow[];
	pendingIds: ReadonlySet<string>;
	keepOneInTry: boolean;
	onReorder: (serverIds: string[]) => void;
	onInTryChange: (serverId: string, inTry: boolean) => void;
	onRemove: (row: NetworkMemberRow) => void;
};

export const MemberList: React.FC<Props> = ({
	rows,
	pendingIds,
	keepOneInTry,
	onReorder,
	onInTryChange,
	onRemove,
}) => {
	const sensors = useSensors(
		useSensor(PointerSensor, { activationConstraint: { distance: 4 } }),
		useSensor(KeyboardSensor, { coordinateGetter: sortableKeyboardCoordinates }),
	);
	const ids = rows.map((row) => row.server.id);
	const tried = rows.filter((row) => row.member.inTry).length;

	const handleDragEnd = ({ active, over }: DragEndEvent) => {
		if (!over || active.id === over.id) return;
		onReorder(arrayMove(ids, ids.indexOf(String(active.id)), ids.indexOf(String(over.id))));
	};

	return (
		<DndContext
			sensors={sensors}
			collisionDetection={closestCenter}
			modifiers={[restrictToVerticalAxis]}
			onDragEnd={handleDragEnd}>
			<SortableContext items={ids} strategy={verticalListSortingStrategy}>
				<ul className='flex flex-col gap-3'>
					{rows.map((row) => (
						<MemberCard
							key={row.server.id}
							row={row}
							pending={pendingIds.has(row.server.id)}
							tryLocked={keepOneInTry && tried === 1 && row.member.inTry}
							onInTryChange={(inTry) => onInTryChange(row.server.id, inTry)}
							onRemove={() => onRemove(row)}
						/>
					))}
				</ul>
			</SortableContext>
		</DndContext>
	);
};
