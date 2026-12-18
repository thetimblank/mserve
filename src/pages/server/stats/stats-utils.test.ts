import { describe, expect, it } from 'vitest';
import { ramBytesDomain, ramPercentDomain, ramPercentTicks, type ChartPoint } from './stats-utils';

const point = (over: Partial<ChartPoint>): ChartPoint => ({
	timestamp: 0,
	online: 1,
	sleeping: 0,
	availability: 1,
	playersOnline: null,
	tps: null,
	ramBytes: null,
	ramUsed: null,
	cpuUsed: null,
	...over,
});

describe('ramPercentDomain', () => {
	it('never drops below 100 so the allocated line is always on the chart', () => {
		expect(ramPercentDomain([])).toEqual([0, 100]);
		expect(ramPercentDomain([point({ ramUsed: 42 }), point({ ramUsed: null })])).toEqual([0, 100]);
	});

	it('grows past 100, rounded up to the next 25, when memory runs over the heap', () => {
		expect(ramPercentDomain([point({ ramUsed: 100 })])).toEqual([0, 100]);
		expect(ramPercentDomain([point({ ramUsed: 90 }), point({ ramUsed: 111.2 })])).toEqual([0, 125]);
		expect(ramPercentDomain([point({ ramUsed: 130 })])).toEqual([0, 150]);
	});

	it('picks tidy ticks', () => {
		expect(ramPercentTicks([0, 100])).toEqual([0, 50, 100]);
		expect(ramPercentTicks([0, 125])).toEqual([0, 50, 100, 125]);
	});
});

describe('ramBytesDomain', () => {
	const GIB = 1024 ** 3;

	it('spans the allocation or the data, whichever is larger', () => {
		expect(ramBytesDomain([point({ ramBytes: 2 * GIB })], 3 * GIB)).toEqual([0, 3 * GIB]);
		expect(ramBytesDomain([point({ ramBytes: 3.4 * GIB })], 3 * GIB)).toEqual([0, 3.4 * GIB]);
	});

	it('lets the axis pick its top without a known allocation', () => {
		expect(ramBytesDomain([point({ ramBytes: GIB })], null)).toEqual([0, 'auto']);
	});
});
