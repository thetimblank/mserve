import { describe, expect, it } from 'vitest';
import { buildBannedEntries, describeIpBan } from './player-actions';

describe('buildBannedEntries', () => {
	it('merges name bans and IP bans, names first, each in file order', () => {
		expect(
			buildBannedEntries(['Griefer', 'Alex'], [{ ip: '10.0.0.1' }, { ip: '10.0.0.2', name: 'Steve' }]),
		).toEqual([
			{ kind: 'player', key: 'player:Griefer', name: 'Griefer' },
			{ kind: 'player', key: 'player:Alex', name: 'Alex' },
			{ kind: 'ip', key: 'ip:10.0.0.1', ip: '10.0.0.1', name: undefined },
			{ kind: 'ip', key: 'ip:10.0.0.2', ip: '10.0.0.2', name: 'Steve' },
		]);
	});

	it('keeps a row for each way a player is banned', () => {
		const entries = buildBannedEntries(['Steve'], [{ ip: '10.0.0.2', name: 'Steve' }]);
		expect(entries.map((entry) => entry.kind)).toEqual(['player', 'ip']);
	});

	it('reads an older backend without IP bans as none', () => {
		expect(buildBannedEntries(['Steve'], undefined)).toHaveLength(1);
		expect(buildBannedEntries(undefined, undefined)).toEqual([]);
	});
});

describe('describeIpBan', () => {
	it('names the player when mserve made the ban, else leaves the IP to show', () => {
		expect(describeIpBan({ name: 'Steve' })).toBe('Steve · IP banned');
		expect(describeIpBan({})).toBeNull();
	});
});
