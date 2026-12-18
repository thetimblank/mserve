/**
 * Shared presets, formatters and chart configs for the server telemetry charts
 * (overview sparklines + the Statistics page). Chart colors map to the global
 * `--chart-1..5` tokens defined in index.css so they follow light/dark theme.
 */
import type { ChartConfig } from '@/components/ui/chart';
import type { TelemetryHistoryPoint } from '@/pages/server/server-types';
import { formatBytes } from '@/lib/utils';

const MINUTE = 60 * 1000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;

export type TimeRangeKey = '15m' | '1h' | '6h' | '24h' | '7d' | '30d';

export type TimeRange = {
	key: TimeRangeKey;
	label: string;
	ms: number;
};

export const TIME_RANGES: TimeRange[] = [
	{ key: '15m', label: '15m', ms: 15 * MINUTE },
	{ key: '1h', label: '1h', ms: HOUR },
	{ key: '6h', label: '6h', ms: 6 * HOUR },
	{ key: '24h', label: '24h', ms: DAY },
	{ key: '7d', label: '7d', ms: 7 * DAY },
	{ key: '30d', label: '30d', ms: 30 * DAY },
];

export const DEFAULT_TIME_RANGE: TimeRangeKey = '1h';

export const getTimeRange = (key: TimeRangeKey): TimeRange =>
	TIME_RANGES.find((range) => range.key === key) ?? TIME_RANGES[1];

/** Target point count for a given range — denser for short windows. */
export const maxPointsForRange = (rangeMs: number): number => {
	if (rangeMs <= HOUR) return 120;
	if (rangeMs <= DAY) return 180;
	return 240;
};

/** Formats an x-axis tick: clock time for short ranges, date for long ones. */
export const formatAxisTime = (ts: number, rangeMs: number): string => {
	const date = new Date(ts);
	if (rangeMs <= DAY) {
		return date.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
	}
	return date.toLocaleDateString([], { month: 'short', day: 'numeric' });
};

/** Full timestamp label used in chart tooltips. */
export const formatTooltipTime = (ts: number): string => new Date(ts).toLocaleString();

export const formatPercent = (value: number | null | undefined): string =>
	value == null ? '–' : `${value.toFixed(value < 10 ? 2 : 1)}%`;

export { formatBytes };

/** One history point in the shape the Recharts charts consume. */
export type ChartPoint = {
	timestamp: number;
	online: number;
	/** 1 while the server was asleep (port held, process down), else 0. */
	sleeping: number;
	/** Tri-state availability height: 1 online, 0.5 sleeping, 0 offline. */
	availability: number;
	playersOnline: number | null;
	tps: number | null;
	ramBytes: number | null;
	ramUsed: number | null;
	cpuUsed: number | null;
};

export const toChartData = (points: TelemetryHistoryPoint[]): ChartPoint[] =>
	points.map((point) => ({
		timestamp: point.timestamp,
		online: point.online ? 1 : 0,
		sleeping: point.sleeping ? 1 : 0,
		availability: point.online ? 1 : point.sleeping ? 0.5 : 0,
		playersOnline: point.playersOnline,
		tps: point.tps,
		ramBytes: point.ramBytes,
		ramUsed: point.ramUsed,
		cpuUsed: point.cpuUsed,
	}));

/** The newest non-null reading of a metric, or `null` when there is none. */
export const latestReading = (data: ChartPoint[], key: keyof ChartPoint): number | null => {
	for (let index = data.length - 1; index >= 0; index -= 1) {
		const value = data[index][key];
		if (value != null) return Number(value);
	}
	return null;
};

/**
 * RAM in use against the server's allocation, e.g. `1843mb / 4096mb`. `allocatedGb`
 * is `null` for auto RAM (no fixed allocation to compare against).
 */
export const formatRamUsage = (ramBytes: number, allocatedGb: number | null): string => {
	const used = `${Math.round(ramBytes / 1048576)}mb`;
	return allocatedGb == null ? used : `${used} / ${allocatedGb * 1024}mb`;
};

// One color token per metric. Kept stable across overview + stats page.
export const METRIC_COLORS = {
	cpu: 'var(--chart-1)',
	ram: 'var(--chart-2)',
	players: 'var(--chart-3)',
	tps: 'var(--chart-4)',
	online: 'var(--chart-5)',
} as const;

export const cpuChartConfig: ChartConfig = { cpuUsed: { label: 'CPU', color: METRIC_COLORS.cpu } };
export const ramPctChartConfig: ChartConfig = { ramUsed: { label: 'RAM', color: METRIC_COLORS.ram } };
export const ramBytesChartConfig: ChartConfig = { ramBytes: { label: 'RAM', color: METRIC_COLORS.ram } };
export const playersChartConfig: ChartConfig = {
	playersOnline: { label: 'Players', color: METRIC_COLORS.players },
};
export const tpsChartConfig: ChartConfig = { tps: { label: 'TPS', color: METRIC_COLORS.tps } };
export const availabilityChartConfig: ChartConfig = {
	availability: { label: 'Availability', color: METRIC_COLORS.online },
};

/** Which unit the Memory chart (and its badge) shows. */
export type RamUnit = 'pct' | 'bytes';

/** Remembers the Memory chart's Percent / Value choice across visits. */
export const RAM_UNIT_STORAGE_KEY = 'mserve.stats.ram-unit';

/** Shown next to the Memory chart's Percent / Value toggle. */
export const RAM_PERCENT_NOTE = 'Java uses some memory outside its heap, so 100–130% is normal.';

/**
 * Percent Y-axis for memory: `[0, max(100, dataMax rounded up)]`, so the
 * "Allocated" line at 100% is always on the chart and an uncapped reading (111%)
 * is never clipped. Rounds up to the next 25 so the top tick stays tidy.
 */
export const ramPercentDomain = (data: ChartPoint[]): [number, number] => {
	let dataMax = 0;
	for (const point of data) {
		if (point.ramUsed != null && Number.isFinite(point.ramUsed) && point.ramUsed > dataMax) {
			dataMax = point.ramUsed;
		}
	}
	return [0, Math.max(100, Math.ceil(dataMax / 25) * 25)];
};

/** Y-axis ticks for {@link ramPercentDomain}: 0, 50, 100, plus the top when it is past 100. */
export const ramPercentTicks = (domain: [number, number]): number[] =>
	domain[1] > 100 ? [0, 50, 100, domain[1]] : [0, 50, 100];

/** Value Y-axis for memory: from 0 up to whichever is larger, the allocation or the data. */
export const ramBytesDomain = (data: ChartPoint[], allocatedBytes: number | null): [number, 'auto' | number] => {
	if (allocatedBytes == null) return [0, 'auto'];
	let dataMax = 0;
	for (const point of data) {
		if (point.ramBytes != null && Number.isFinite(point.ramBytes) && point.ramBytes > dataMax) {
			dataMax = point.ramBytes;
		}
	}
	return [0, Math.max(allocatedBytes, dataMax)];
};
