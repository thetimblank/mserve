import { beforeEach, describe, expect, it } from 'vitest';

import type { Server } from '@/data/servers';
import { createDefaultNetwork, type ManagedNetwork, type NetworkMember } from '@/lib/network-schema';
import { createFakeServerFiles } from '@/test/fake-server-files';
import { removeMembers, reorderMembers } from './membership';
import { planNetwork, writeNetworkChanges } from './plan';

const server = (id: string, provider: string): Server =>
	({
		id,
		name: id,
		directory: `C:/servers/${id}`,
		provider: { name: provider, minecraft_version: '1.21.4' },
		status: 'offline',
	}) as Server;

const servers = [server('proxy', 'velocity'), server('lobby', 'paper'), server('sky', 'paper')];

const member = (serverId: string, tryIndex: number): NetworkMember => ({
	serverId,
	alias: serverId,
	host: '127.0.0.1',
	port: 25566 + tryIndex,
	inTry: true,
	tryIndex,
	original: { onlineMode: true, serverIp: '', port: 25600 },
});

const network: ManagedNetwork = {
	...createDefaultNetwork('Net'),
	proxyServerId: 'proxy',
	basePort: 25565,
	members: [member('lobby', 0), member('sky', 1)],
};

const PROPERTIES = 'server-port=25565\nonline-mode=true\n';
let fake: ReturnType<typeof createFakeServerFiles>;

const save = async (record: ManagedNetwork) => {
	const plan = await planNetwork(record, [record], servers);
	await writeNetworkChanges(plan.changes);
	return plan;
};
const properties = (id: string) => fake.read(`C:/servers/${id}/server.properties`) ?? '';
const proxyConfig = () => fake.read('C:/servers/proxy/velocity.toml') ?? '';

beforeEach(() => {
	fake = createFakeServerFiles();
	fake.install();
	fake.files.set('C:/servers/lobby/server.properties', PROPERTIES);
	fake.files.set('C:/servers/sky/server.properties', PROPERTIES);
});

describe('planNetwork', () => {
	it('writes every server once, then has nothing left to do', async () => {
		await save(network);

		expect(properties('lobby')).toContain('server-port=25566');
		expect(properties('sky')).toContain('server-port=25567');
		expect(fake.read('C:/servers/proxy/forwarding.secret')).toBe(`${network.forwarding.secret}\n`);
		expect(fake.ports.get('C:/servers/proxy')).toBe(25565);
		expect(fake.ports.get('C:/servers/sky')).toBe(25567);
		expect((await planNetwork(network, [network], servers)).changes).toEqual([]);
	});

	it('writes only the proxy config for a reorder', async () => {
		await save(network);
		fake.writes.length = 0;

		await save(reorderMembers(network, ['sky', 'lobby']));
		expect(fake.writes).toEqual(['C:/servers/proxy/velocity.toml']);
	});

	it('moves the port mserve checks with the public port', async () => {
		await save(network);
		fake.writes.length = 0;

		await save({ ...network, basePort: 25590 });
		expect(fake.ports.get('C:/servers/proxy')).toBe(25590);
		expect(fake.writes).toEqual(['C:/servers/proxy/velocity.toml', 'C:/servers/proxy/mserve.json']);
	});

	it('drops a removed backend and gives its settings back', async () => {
		await save(network);
		await save(removeMembers(network, ['sky']));

		expect(proxyConfig()).not.toContain('sky');
		expect(properties('sky')).toContain('online-mode=true');
		expect(properties('sky')).toContain('server-port=25600');
		expect(fake.read('C:/servers/sky/config/paper-global.yml')).toContain('enabled: false');
	});

	it('does not give a backend a name the config has in another case', async () => {
		fake.files.set(
			'C:/servers/proxy/velocity.toml',
			'[servers]\nLobby = "example.com:25565"\ntry = ["Lobby"]\n\n[forced-hosts]\n',
		);
		const added = { ...network, members: [{ ...member('lobby', 0), alias: undefined }] };

		const plan = await planNetwork(added, [added], servers);
		expect(plan.aliases.get('lobby')).toBe('lobby-2');
	});

	it('does not restore a backend that has moved to another proxy since', async () => {
		await save(network);
		const left = removeMembers(network, ['sky']);
		const other: ManagedNetwork = {
			...createDefaultNetwork('Other'),
			proxyServerId: 'proxy',
			members: [member('sky', 0)],
		};

		const plan = await planNetwork(left, [left, other], servers);
		expect(plan.changes.map((change) => change.serverId)).toEqual(['proxy']);
	});

	it('plans against what is staged while a server runs, so edits add up', async () => {
		await save(network);
		fake.running.add('C:/servers/proxy');

		const moved = { ...network, basePort: 25590 };
		await save(moved);
		await save(reorderMembers(moved, ['sky', 'lobby']));

		expect(fake.files.get('C:/servers/proxy/velocity.toml')).toContain('0.0.0.0:25565');
		expect(proxyConfig()).toContain('0.0.0.0:25590');
		expect(proxyConfig().replace(/\s/g, '')).toContain('try=["sky","lobby"]');
	});

	it('changes nothing when the proxy config cannot be read', async () => {
		fake.files.set('C:/servers/proxy/velocity.toml', 'bind = "0.0.0.0');
		const plan = await planNetwork(network, [network], servers);

		expect(plan.changes).toEqual([]);
		expect(plan.problems[0]?.message).toContain("velocity.toml can't be read");
	});

	it('tells the backend what each file was planned from, also that it did not exist (BUG-136)', async () => {
		await save(network);

		expect(fake.loaded.get('C:/servers/lobby/server.properties')).toBe(PROPERTIES);
		// Created since by the server, one of these would be an outside change.
		for (const file of ['proxy/velocity.toml', 'proxy/forwarding.secret', 'lobby/config/paper-global.yml']) {
			expect(fake.loaded.get(`C:/servers/${file}`)).toBe('');
		}
	});

	it('writes no file twice, which would read as an outside change the second time', async () => {
		fake.files.set('C:/servers/sky/paper.yml', 'settings:\n  velocity-support:\n    enabled: true\n');
		await save(network);
		fake.writes.length = 0;

		await save({ ...removeMembers(network, ['sky']), basePort: 25590 });
		expect(new Set(fake.writes).size).toBe(fake.writes.length);
		expect(fake.writes).toContain('C:/servers/sky/paper.yml');
	});

	it('reports the write that failed and retries it on the next plan', async () => {
		fake.broken.add('C:/servers/lobby/server.properties');
		const plan = await planNetwork(network, [network], servers);
		const results = await writeNetworkChanges(plan.changes);

		expect(results.filter((result) => result.error)).toHaveLength(1);
		expect(properties('sky')).toContain('server-port=25567');

		fake.broken.clear();
		const again = await planNetwork(network, [network], servers);
		expect(again.changes.map((change) => `${change.serverId} ${change.target}`)).toEqual([
			'lobby server.properties',
		]);
	});
});
