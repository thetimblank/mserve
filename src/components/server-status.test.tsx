import { describe, expect, it } from 'vitest';
import { render, waitFor } from '@testing-library/react';
import { LazyMotion, domAnimation } from 'motion/react';
import type { Server, ServerStatus as ServerStatusValue } from '@/data/servers';
import ServerStatusView from './server-status';

const ALL_STATUSES: ServerStatusValue[] = ['offline', 'starting', 'online', 'closing', 'crashed', 'sleeping'];
const LABELS: Record<ServerStatusValue, string> = {
	offline: 'Offline',
	starting: 'Starting',
	online: 'Online',
	closing: 'Stopping',
	crashed: 'Crashed',
	sleeping: 'Sleeping',
};

const makeServer = (status: ServerStatusValue, tps?: number): Server =>
	({ id: 'srv-1', name: 'Test', status, stats: { tps } }) as unknown as Server;

const view = (server: Server, size?: 'md' | 'lg' | 'xl') => (
	<LazyMotion features={domAnimation} strict>
		<ServerStatusView server={server} size={size} />
	</LazyMotion>
);

const slots = (root: ParentNode) => ({
	trigger: root.querySelector('[data-slot="server-status"]'),
	glyph: root.querySelector('[data-slot="server-status-glyph"]'),
	tps: root.querySelector('[data-slot="server-status-tps"]'),
	labelSlot: root.querySelector('[data-slot="server-status-label-slot"]'),
	sizers: Array.from(root.querySelectorAll('[data-slot="server-status-label-sizer"]')),
	labels: Array.from(root.querySelectorAll('[data-slot="server-status-label"]')),
});

/** The label text a screen reader would find: the label slot minus aria-hidden parts. */
const exposedLabels = (root: ParentNode) =>
	slots(root)
		.labels.filter((el) => !el.closest('[aria-hidden="true"]'))
		.map((el) => el.textContent);

describe('ServerStatus structure', () => {
	it.each(ALL_STATUSES)('renders the same slots for %s', (status) => {
		const { container } = render(view(makeServer(status, 19.5)));
		const s = slots(container);
		expect(s.trigger).not.toBeNull();
		expect(s.trigger).toHaveAttribute('data-status', status);
		expect(s.glyph).not.toBeNull();
		expect(s.tps).not.toBeNull();
		expect(s.labelSlot).not.toBeNull();
		// One sizer per possible label, so the slot is as wide as the widest one.
		expect(s.sizers.map((el) => el.textContent)).toEqual(Object.values(LABELS));
	});

	it.each(ALL_STATUSES)('exposes only the current label for %s', (status) => {
		const { container } = render(view(makeServer(status)));
		expect(exposedLabels(container)).toEqual([LABELS[status]]);
		for (const sizer of slots(container).sizers) {
			expect(sizer).toHaveAttribute('aria-hidden', 'true');
		}
	});

	it.each(ALL_STATUSES)('renders a tooltip trigger for %s', (status) => {
		const { container } = render(view(makeServer(status)));
		const trigger = slots(container).trigger!;
		expect(trigger).toHaveAttribute('data-state');
		expect(trigger.tagName).toBe('BUTTON');
	});

	it.each(['md', 'lg', 'xl'] as const)('keeps one glyph slot size for every state at size %s', (size) => {
		const classNames = new Set(
			ALL_STATUSES.map((status) => {
				const { container, unmount } = render(view(makeServer(status, 20), size));
				const s = slots(container);
				const classes = `${s.trigger!.className}|${s.glyph!.className}|${s.labelSlot!.className}`;
				unmount();
				return classes.replace(/text-(red|yellow|green|indigo|orange)-\d+/g, '');
			}),
		);
		expect(classNames.size).toBe(1);
	});

	it('shows the TPS reading only while online', () => {
		const online = render(view(makeServer('online', 19.87)));
		expect(slots(online.container).tps).toHaveTextContent('19.9');
		online.unmount();

		const offline = render(view(makeServer('offline', 19.87)));
		expect(slots(offline.container).tps).toBeEmptyDOMElement();
	});

	it('swaps the exposed label when the status changes', async () => {
		const { container, rerender } = render(view(makeServer('offline')));
		expect(exposedLabels(container)).toEqual(['Offline']);

		for (const status of ['starting', 'online', 'closing', 'offline'] as const) {
			rerender(view(makeServer(status)));
			await waitFor(() => expect(exposedLabels(container)).toEqual([LABELS[status]]));
			// The structure never changes, only the current label does.
			expect(slots(container).sizers).toHaveLength(ALL_STATUSES.length);
			expect(slots(container).glyph).not.toBeNull();
		}
	});
});
