import type { Server, ServerStatus as ServerStatusValue } from '@/data/servers';
import { useReducedMotionSetting } from '@/data/user';
import { cn } from '@/lib/utils';
import { AnimatePresence, m, useReducedMotion } from 'motion/react';
import { Circle, CircleAlert, LoaderCircle, Moon } from 'lucide-react';
import React from 'react';
import { Tooltip, TooltipContent, TooltipTrigger } from './ui/tooltip';

interface Props {
	server: Server;
	size?: 'md' | 'lg' | 'xl';
}

/** Cross-fade length for the glyph and label, in seconds. */
const FADE_SECONDS = 0.18;

type GlyphKind = 'offline' | 'spinner' | 'online' | 'crashed' | 'sleeping';

/** Every state renders the same structure; only these per-state values differ. */
const STATUS_META: Record<
	ServerStatusValue,
	{ glyph: GlyphKind; label: string; color: string; tooltip: string }
> = {
	offline: { glyph: 'offline', label: 'Offline', color: 'text-red-400', tooltip: 'The server is not running' },
	starting: { glyph: 'spinner', label: 'Starting', color: 'text-yellow-500', tooltip: 'The server is starting up' },
	online: { glyph: 'online', label: 'Online', color: 'text-green-500', tooltip: 'The server is running' },
	closing: {
		glyph: 'spinner',
		label: 'Stopping',
		color: 'text-yellow-500',
		tooltip: 'The server is shutting down',
	},
	crashed: {
		glyph: 'crashed',
		label: 'Crashed',
		color: 'text-red-500',
		tooltip: 'The server stopped unexpectedly. Check the console for details.',
	},
	sleeping: {
		glyph: 'sleeping',
		label: 'Sleeping',
		color: 'text-indigo-400',
		tooltip: 'The server is asleep and wakes when a player connects',
	},
};

const STATUS_ORDER: ServerStatusValue[] = ['offline', 'starting', 'online', 'closing', 'crashed', 'sleeping'];

const SIZE_CLASSES = {
	md: {
		container: 'gap-1',
		visual: 'size-16',
		icon: 'size-10',
		tps: 'max-w-16 max-h-16 text-base',
		status: 'text-base',
	},
	lg: {
		container: 'gap-2',
		visual: 'size-20',
		icon: 'size-12',
		tps: 'max-w-20 max-h-20 text-lg',
		status: 'text-lg',
	},
	xl: {
		container: 'gap-2',
		visual: 'size-30',
		icon: 'size-16',
		tps: 'max-w-30 max-h-30 text-2xl',
		status: 'text-xl',
	},
} as const;

/** Ring and number color for an online server, by how close its TPS is to 20. */
const tpsColor = (tps: number | null): string => {
	if (tps === null) return 'text-green-500';
	if (tps <= 10) return 'text-red-800';
	if (tps <= 15) return 'text-red-400';
	if (tps <= 17) return 'text-orange-500';
	if (tps <= 18) return 'text-yellow-500';
	if (tps <= 19) return 'text-green-600';
	return 'text-green-500';
};

const ServerStatus: React.FC<Props> = ({ server, size = 'md' }) => {
	const prefersReducedMotion = useReducedMotion();
	const reducedMotionSetting = useReducedMotionSetting();
	const reduceMotion = Boolean(prefersReducedMotion || reducedMotionSetting);

	const classes = SIZE_CLASSES[size];
	const meta = STATUS_META[server.status];
	const rawTps = typeof server.stats.tps === 'number' ? server.stats.tps : null;
	const tps = rawTps !== null && Number.isFinite(rawTps) && rawTps > 0 ? rawTps : null;
	const isOnline = server.status === 'online';
	const showTps = isOnline && tps !== null;
	const glyphColor = isOnline ? tpsColor(tps) : meta.color;

	const fade = {
		initial: { opacity: 0 },
		animate: { opacity: 1 },
		exit: { opacity: 0 },
		transition: { duration: reduceMotion ? 0 : FADE_SECONDS, ease: 'easeInOut' as const },
	};

	const glyph = (() => {
		switch (meta.glyph) {
			case 'spinner':
				return <LoaderCircle className={cn('animate-spin', classes.visual)} />;
			case 'crashed':
				return <CircleAlert className={classes.visual} />;
			case 'sleeping':
				return <Moon className={classes.icon} />;
			default:
				return <Circle className={classes.visual} />;
		}
	})();

	return (
		<Tooltip>
			<TooltipTrigger
				data-slot='server-status'
				data-status={server.status}
				className={cn(
					'flex cursor-default flex-col items-center rounded-md transition-colors duration-200',
					meta.color,
					classes.container,
				)}>
				{/* Fixed-size glyph slot: every state paints inside the same box. The two
				    spinning states share a key, so Starting to Stopping keeps one spinner. */}
				<span data-slot='server-status-glyph' className={cn('relative block shrink-0', classes.visual)}>
					<AnimatePresence initial={false}>
						<m.span
							key={meta.glyph}
							{...fade}
							className={cn(
								'absolute inset-0 flex items-center justify-center transition-colors duration-200',
								glyphColor,
							)}>
							{glyph}
						</m.span>
					</AnimatePresence>
					{/* Reserved TPS slot: always present, filled only while online with a reading. */}
					<span
						data-slot='server-status-tps'
						className='pointer-events-none absolute inset-0 flex items-center justify-center'>
						<AnimatePresence initial={false}>
							{showTps && (
								<m.span
									key='tps'
									{...fade}
									className={cn(
										'overflow-hidden font-bold transition-colors duration-200',
										classes.tps,
										glyphColor,
									)}>
									{tps.toPrecision(3)}
								</m.span>
							)}
						</AnimatePresence>
					</span>
				</span>
				{/* Label slot: every label is stacked in one grid cell, so the slot is as wide
				    as the widest label. The sizers are hidden from assistive tech. */}
				<span data-slot='server-status-label-slot' className={cn('grid justify-items-center', classes.status)}>
					{STATUS_ORDER.map((status) => (
						<span
							key={status}
							data-slot='server-status-label-sizer'
							aria-hidden='true'
							className='invisible col-start-1 row-start-1 font-bold uppercase'>
							{STATUS_META[status].label}
						</span>
					))}
					<AnimatePresence initial={false}>
						<m.span
							key={meta.label}
							data-slot='server-status-label'
							{...fade}
							className={cn(
								'col-start-1 row-start-1 font-bold uppercase',
								meta.glyph === 'spinner' && !reduceMotion && 'animate-pulse',
							)}>
							{meta.label}
						</m.span>
					</AnimatePresence>
				</span>
			</TooltipTrigger>
			<TooltipContent>
				<p className='font-bold'>{showTps ? 'Server TPS (Ticks per second)' : meta.tooltip}</p>
			</TooltipContent>
		</Tooltip>
	);
};

export default ServerStatus;
