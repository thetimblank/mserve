import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import type { Server } from '@/data/servers';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { createDefaultServerSetupForm } from '@/lib/mserve-sync';
import type { TelemetryHistoryPoint } from './server-types';
import { RAM_UNIT_STORAGE_KEY } from './stats/stats-utils';
import ServerStatisticsTab from './server-statistics-tab';

const GIB = 1024 ** 3;
const experience = { level: 'standard' };

vi.mock('@/data/user', async (importOriginal) => ({
	...(await importOriginal<typeof import('@/data/user')>()),
	useExperience: () => ({ atLeast: () => experience.level !== 'beginner' }),
	useReducedMotionSetting: () => true,
}));

let points: TelemetryHistoryPoint[] = [];
vi.mock('./stats/use-server-telemetry-history', () => ({
	useServerTelemetryHistory: () => ({ points, isLoading: false, error: null, updatedAt: 1, refetch: vi.fn() }),
}));

// Recharts needs real layout; expose the wiring the tab hands each chart instead.
vi.mock('./stats/telemetry-area-chart', () => ({
	default: (props: {
		title: string;
		badge?: React.ReactNode;
		headerAction?: React.ReactNode;
		dataKey: string;
		yDomain?: unknown[];
		referenceLine?: { y: number; label: string };
	}) => (
		<section aria-label={props.title} data-key={props.dataKey} data-domain={JSON.stringify(props.yDomain)}>
			<span data-testid={`${props.title}-badge`}>{props.badge}</span>
			<span data-testid={`${props.title}-line`}>
				{props.referenceLine ? `${props.referenceLine.label}@${props.referenceLine.y}` : ''}
			</span>
			{props.headerAction}
		</section>
	),
}));

const point = (over: Partial<TelemetryHistoryPoint>): TelemetryHistoryPoint =>
	({
		timestamp: 1,
		online: true,
		sleeping: false,
		playersOnline: null,
		tps: null,
		ramBytes: null,
		ramUsed: null,
		cpuUsed: null,
		...over,
	}) as TelemetryHistoryPoint;

const makeServer = (over: Partial<Server> = {}): Server => ({
	...buildCreatedServer(createDefaultServerSetupForm(), { id: 'srv', file: 'server.jar', directory: 'C:/servers/srv' }),
	ram: 3,
	ram_mode: 'manual',
	...over,
});

const memory = () => screen.getByRole('region', { name: 'Memory usage' });

beforeEach(() => {
	// Radix's tooltip popper measures with ResizeObserver, which jsdom lacks.
	vi.stubGlobal(
		'ResizeObserver',
		class {
			observe() {}
			unobserve() {}
			disconnect() {}
		},
	);
	localStorage.clear();
	experience.level = 'standard';
	points = [point({ ramBytes: 3.4 * GIB, ramUsed: 111.1 })];
});

afterEach(() => {
	vi.unstubAllGlobals();
});

describe('ServerStatisticsTab memory chart', () => {
	it('defaults to Percent: uncapped badge, allocated line at 100 and a domain that fits 111%', () => {
		render(<ServerStatisticsTab server={makeServer()} />);

		expect(memory()).toHaveAttribute('data-key', 'ramUsed');
		expect(screen.getByTestId('Memory usage-badge')).toHaveTextContent('111%');
		expect(screen.getByTestId('Memory usage-line')).toHaveTextContent('Allocated@100');
		expect(memory()).toHaveAttribute('data-domain', '[0,125]');
		expect(screen.getByRole('radio', { name: 'Percent' })).toBeChecked();
	});

	it('Value mode shows the allocation next to the reading from Standard up, plain bytes for Beginner', () => {
		const { unmount } = render(<ServerStatisticsTab server={makeServer()} />);
		fireEvent.click(screen.getByRole('radio', { name: 'Value' }));

		expect(memory()).toHaveAttribute('data-key', 'ramBytes');
		expect(screen.getByTestId('Memory usage-badge')).toHaveTextContent('3482mb / 3072mb');
		expect(screen.getByTestId('Memory usage-line')).toHaveTextContent(`Allocated@${3 * GIB}`);
		unmount();

		experience.level = 'beginner';
		render(<ServerStatisticsTab server={makeServer()} />);
		expect(screen.getByTestId('Memory usage-badge')).not.toHaveTextContent('/');
		expect(screen.getByTestId('Memory usage-badge')).toHaveTextContent(/GB|MB/);
	});

	it('remembers the choice in localStorage', () => {
		const { unmount } = render(<ServerStatisticsTab server={makeServer()} />);
		fireEvent.click(screen.getByRole('radio', { name: 'Value' }));
		expect(JSON.parse(localStorage.getItem(RAM_UNIT_STORAGE_KEY) ?? 'null')).toBe('bytes');
		unmount();

		render(<ServerStatisticsTab server={makeServer()} />);
		expect(memory()).toHaveAttribute('data-key', 'ramBytes');
	});

	it('is Value only, with no toggle or allocated line, when the heap is unknown', () => {
		// A stopped auto-RAM server has no live -Xmx to measure against.
		render(<ServerStatisticsTab server={makeServer({ ram_mode: 'auto' })} />);

		expect(memory()).toHaveAttribute('data-key', 'ramBytes');
		expect(screen.queryByRole('radio', { name: 'Percent' })).not.toBeInTheDocument();
		expect(screen.queryByRole('button', { name: 'About memory usage' })).not.toBeInTheDocument();
		expect(screen.getByTestId('Memory usage-line')).toBeEmptyDOMElement();
	});

	it('explains the off-heap memory in a tooltip', async () => {
		render(<ServerStatisticsTab server={makeServer()} />);
		fireEvent.focus(screen.getByRole('button', { name: 'About memory usage' }));
		expect(
			(await screen.findAllByText('Java uses some memory outside its heap, so 100–130% is normal.')).length,
		).toBeGreaterThan(0);
	});
});
