/**
 * Dedicated per-server Statistics page: timeline graphs of CPU, RAM, players,
 * TPS and online availability, pulled from the SQLite telemetry history via
 * {@link useServerTelemetryHistory}. Range is user-selectable.
 */
import React from 'react';
import { Activity, Cpu, Info, MemoryStick, Power, Users } from 'lucide-react';

import { SegmentedControl, type SegmentedControlOption } from '@/components/ui/segmented-control';
import { Tooltip, TooltipContent, TooltipTrigger } from '@/components/ui/tooltip';
import type { Server } from '@/data/servers';
import { useExperience } from '@/data/user';
import { getServerProviderCapabilities } from '@/lib/server-provider-capabilities';

import TelemetryAreaChart from './stats/telemetry-area-chart';
import { useRamUnit } from './stats/use-ram-unit';
import { useServerTelemetryHistory } from './stats/use-server-telemetry-history';
import { resolveHeapGb } from '@/lib/ram-utils';
import {
	DEFAULT_TIME_RANGE,
	METRIC_COLORS,
	RAM_PERCENT_NOTE,
	TIME_RANGES,
	availabilityChartConfig,
	cpuChartConfig,
	formatBytes,
	formatRamUsage,
	getTimeRange,
	latestReading,
	maxPointsForRange,
	playersChartConfig,
	ramBytesDomain,
	ramBytesChartConfig,
	ramPctChartConfig,
	ramPercentDomain,
	ramPercentTicks,
	toChartData,
	tpsChartConfig,
	type ChartPoint,
	type RamUnit,
	type TimeRangeKey,
} from './stats/stats-utils';

type Props = {
	server: Server;
};

const RAM_UNIT_OPTIONS: SegmentedControlOption<RamUnit>[] = [
	{ value: 'pct', label: 'Percent' },
	{ value: 'bytes', label: 'Value' },
];

const TIME_RANGE_OPTIONS: SegmentedControlOption<TimeRangeKey>[] = TIME_RANGES.map((range) => ({
	value: range.key,
	label: range.label,
}));

const pctTick = (value: number) => `${Math.round(value)}%`;
const countTick = (value: number) => String(Math.round(value));
const tpsTick = (value: number) => value.toFixed(1);
const availabilityTick = (value: number) =>
	value >= 1 ? 'Online' : value >= 0.5 ? 'Sleeping' : 'Offline';

/** Latest non-null reading of a metric, formatted for the card badge. */
const latestBadge = (
	data: ChartPoint[],
	key: keyof ChartPoint,
	format: (value: number) => string,
): string | undefined => {
	const value = latestReading(data, key);
	return value == null ? undefined : format(value);
};

const ServerStatisticsTab: React.FC<Props> = ({ server }) => {
	const [rangeKey, setRangeKey] = React.useState<TimeRangeKey>(DEFAULT_TIME_RANGE);
	const [storedRamUnit, setRamUnit] = useRamUnit();

	const range = getTimeRange(rangeKey);
	const { supportsTpsCommand } = getServerProviderCapabilities(server.provider);
	const showRamAllocation = useExperience().atLeast('standard');
	// Without a known heap (an adopted external server, or an auto-RAM server that is
	// stopped) there is nothing to take a percent of: Value only, toggle hidden.
	const heapGb = resolveHeapGb(server);
	const hasHeap = heapGb != null;
	const ramUnit: RamUnit = hasHeap ? storedRamUnit : 'bytes';
	const allocatedBytes = heapGb == null ? null : heapGb * 1024 ** 3;

	const { points, isLoading, updatedAt } = useServerTelemetryHistory(server.id, range.ms, {
		maxPoints: maxPointsForRange(range.ms),
	});
	const data = React.useMemo(() => toChartData(points), [points]);

	// The badge follows the toggle for every tier; Standard and above also see the
	// allocation next to the value (`3412mb / 3072mb`).
	const ramBadge = React.useMemo(() => {
		if (ramUnit === 'pct') return latestBadge(data, 'ramUsed', pctTick);
		const ramBytes = latestReading(data, 'ramBytes');
		if (ramBytes == null) return undefined;
		return showRamAllocation ? formatRamUsage(ramBytes, heapGb) : formatBytes(ramBytes);
	}, [ramUnit, data, showRamAllocation, heapGb]);

	const ramPctDomain = React.useMemo(() => ramPercentDomain(data), [data]);
	const ramPctTicks = React.useMemo(() => ramPercentTicks(ramPctDomain), [ramPctDomain]);
	const ramValueDomain = React.useMemo(() => ramBytesDomain(data, allocatedBytes), [data, allocatedBytes]);

	return (
		<div className='h-[calc(100vh-200px)] overflow-y-auto app-scroll-area app-scroll-stable pb-4'>
			<div className='mb-4 flex flex-wrap items-center justify-between gap-3'>
				<div className='flex items-center gap-3 text-sm text-muted-foreground'>
					<span>
						{isLoading && points.length === 0
							? 'Loading…'
							: updatedAt
								? `Updated ${new Date(updatedAt).toLocaleTimeString()}`
								: 'No data yet'}
					</span>
				</div>
				<SegmentedControl
					size='sm'
					aria-label='Time range'
					value={rangeKey}
					onValueChange={setRangeKey}
					options={TIME_RANGE_OPTIONS}
				/>
			</div>

			<div className='grid gap-4 xl:grid-cols-2'>
				<TelemetryAreaChart
					className='xl:col-span-2'
					title='Availability'
					icon={<Power className='size-4' />}
					config={availabilityChartConfig}
					data={data}
					dataKey='availability'
					color={METRIC_COLORS.online}
					rangeMs={range.ms}
					valueFormatter={availabilityTick}
					yDomain={[0, 1]}
					yTicks={[0, 0.5, 1]}
					stepped
				/>

				<TelemetryAreaChart
					title='CPU usage'
					icon={<Cpu className='size-4' />}
					badge={latestBadge(data, 'cpuUsed', pctTick)}
					config={cpuChartConfig}
					data={data}
					dataKey='cpuUsed'
					color={METRIC_COLORS.cpu}
					rangeMs={range.ms}
					valueFormatter={pctTick}
					yDomain={[0, 100]}
				/>

				<TelemetryAreaChart
					title='Memory usage'
					icon={<MemoryStick className='size-4' />}
					badge={ramBadge}
					headerAction={
						hasHeap ? (
							<div className='flex items-center gap-2'>
								<Tooltip>
									<TooltipTrigger asChild>
										<button
											type='button'
											aria-label='About memory usage'
											className='rounded-full text-muted-foreground outline-none hover:text-foreground focus-visible:ring-[3px] focus-visible:ring-ring/50'>
											<Info className='size-4' />
										</button>
									</TooltipTrigger>
									<TooltipContent>{RAM_PERCENT_NOTE}</TooltipContent>
								</Tooltip>
								<SegmentedControl
									size='sm'
									aria-label='Memory unit'
									value={ramUnit}
									onValueChange={setRamUnit}
									options={RAM_UNIT_OPTIONS}
								/>
							</div>
						) : undefined
					}
					referenceLine={
						hasHeap ? { y: ramUnit === 'pct' ? 100 : (allocatedBytes ?? 0), label: 'Allocated' } : undefined
					}
					config={ramUnit === 'pct' ? ramPctChartConfig : ramBytesChartConfig}
					data={data}
					dataKey={ramUnit === 'pct' ? 'ramUsed' : 'ramBytes'}
					color={METRIC_COLORS.ram}
					rangeMs={range.ms}
					valueFormatter={ramUnit === 'pct' ? pctTick : formatBytes}
					yDomain={ramUnit === 'pct' ? ramPctDomain : ramValueDomain}
					yTicks={ramUnit === 'pct' ? ramPctTicks : undefined}
				/>

				<TelemetryAreaChart
					title='Players online'
					icon={<Users className='size-4' />}
					badge={latestBadge(data, 'playersOnline', countTick)}
					config={playersChartConfig}
					data={data}
					dataKey='playersOnline'
					color={METRIC_COLORS.players}
					rangeMs={range.ms}
					valueFormatter={countTick}
					yDomain={[0, 'auto']}
					stepped
				/>

				{supportsTpsCommand && (
					<TelemetryAreaChart
						title='TPS'
						icon={<Activity className='size-4' />}
						badge={latestBadge(data, 'tps', tpsTick)}
						config={tpsChartConfig}
						data={data}
						dataKey='tps'
						color={METRIC_COLORS.tps}
						rangeMs={range.ms}
						valueFormatter={tpsTick}
						yDomain={[0, 20]}
					/>
				)}
			</div>
		</div>
	);
};

export default ServerStatisticsTab;
