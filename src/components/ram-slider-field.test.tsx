import { beforeEach, describe, expect, it, vi } from 'vitest';
import { fireEvent, render, screen } from '@testing-library/react';
import RamSliderField from './ram-slider-field';
import { mockInvoke } from '@/test/tauri-mock';

let advanced = false;
vi.mock('@/data/user', () => ({
	useExperience: () => ({ atLeast: (level: string) => (level === 'advanced' ? advanced : true) }),
}));
// Windows reserves 2 GB, so a 32 GB PC has a hard max of 30 and a soft max of 16.
vi.mock('@/lib/platform', () => ({ isWindows: true }));

const renderSlider = (value: number) => render(<RamSliderField id='ram' value={value} onChange={vi.fn()} />);

describe('RamSliderField soft cap', () => {
	beforeEach(() => {
		// Radix's slider and tooltip measure with ResizeObserver, which jsdom lacks.
		vi.stubGlobal(
			'ResizeObserver',
			class {
				observe() {}
				unobserve() {}
				disconnect() {}
			},
		);
		advanced = false;
		mockInvoke('get_system_memory_gb', () => 32);
	});

	it('stops at the soft max and offers Allow more', async () => {
		renderSlider(4);
		expect(await screen.findByText('Allow more')).toBeInTheDocument();
		expect(screen.getByText('16G')).toBeInTheDocument();
		expect(screen.queryByText('24G')).not.toBeInTheDocument();
	});

	it('extends to the real max after clicking Allow more', async () => {
		renderSlider(4);
		fireEvent.click(await screen.findByText('Allow more'));
		expect(screen.queryByText('Allow more')).not.toBeInTheDocument();
		expect(screen.getByText('24G')).toBeInTheDocument();
	});

	it('opens unlocked when the value is already above the soft max', async () => {
		renderSlider(20);
		expect(await screen.findByText('24G')).toBeInTheDocument();
		expect(screen.queryByText('Allow more')).not.toBeInTheDocument();
		expect(screen.getByText('20 GB')).toBeInTheDocument();
	});

	it('shows the full range and no link at the Advanced level', async () => {
		advanced = true;
		renderSlider(4);
		expect(await screen.findByText('24G')).toBeInTheDocument();
		expect(screen.queryByText('Allow more')).not.toBeInTheDocument();
	});
});
