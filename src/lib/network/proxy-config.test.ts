import { describe, expect, it } from 'vitest';
import * as TOML from '@iarna/toml';

import { buildProxyConfig, mergeTryOrder, readProxyConfig, type ProxyDesired } from './proxy-config';

const VELOCITY = `# Config version. Do not change this
config-version = "2.7"

# What port should the proxy be bound to?
bind = "0.0.0.0:25565"

# Should we authenticate players with Mojang?
online-mode = true

player-info-forwarding-mode = "NONE"
forwarding-secret-file = "forwarding.secret"

[servers]
# Configure your servers here.
lobby = "127.0.0.1:30066"
factions = "127.0.0.1:30067"
minigames = "127.0.0.1:30068"

# In what order we should try servers when a player logs in or is kicked from a server.
try = [
    "lobby"
]

[forced-hosts]
# Configure your forced hosts here.
"lobby.example.com" = [
    "lobby"
]
"factions.example.com" = [
    "factions"
]

[advanced]
compression-threshold = 256
`;

const BUNGEE = `# Proxy settings
server_connect_timeout: 5000
listeners:
- query_port: 25577
  motd: '&1Another Bungee server'
  priorities:
  - lobby
  host: 0.0.0.0:25577 # the public address
  forced_hosts:
    pvp.md-5.net: pvp
ip_forward: false
online_mode: true
servers:
  lobby:
    motd: '&1Just another BungeeCord - Forced Host'
    address: localhost:25565
    restricted: false
`;

const desired = (over: Partial<ProxyDesired> = {}): ProxyDesired => ({
	port: 25565,
	members: [
		{ alias: 'hub', address: '127.0.0.1:25566', inTry: true },
		{ alias: 'survival', address: '127.0.0.1:25567', inTry: true },
	],
	removed: [],
	...over,
});

const velocity = (text: string) => TOML.parse(text) as Record<string, any>;

describe('velocity.toml', () => {
	it('reads the port, the servers and the try list', () => {
		expect(readProxyConfig('velocity', VELOCITY)).toMatchObject({
			port: 25565,
			onlineMode: true,
			tryOrder: ['lobby'],
		});
	});

	it('adds the backends in card order, drops the stock entries and keeps the comments', () => {
		const next = buildProxyConfig('velocity', VELOCITY, desired()) as string;
		const config = velocity(next);

		expect(config.servers).toEqual({
			hub: '127.0.0.1:25566',
			survival: '127.0.0.1:25567',
			try: ['hub', 'survival'],
		});
		expect(config['player-info-forwarding-mode']).toBe('modern');
		expect(config['forced-hosts']).toEqual({});
		expect(config.advanced).toEqual({ 'compression-threshold': 256 });
		expect(next).toContain('# Should we authenticate players with Mojang?');
		expect(next).toContain('# Configure your servers here.');
		// Planning again changes nothing.
		expect(buildProxyConfig('velocity', next, desired())).toBeNull();
	});

	it('follows the card order and leaves a switched off backend out of the try list', () => {
		const first = buildProxyConfig('velocity', VELOCITY, desired()) as string;
		const members = [...desired().members].reverse();
		const reordered = buildProxyConfig('velocity', first, desired({ members })) as string;
		expect(velocity(reordered).servers.try).toEqual(['survival', 'hub']);

		members[0] = { ...members[0], inTry: false };
		const without = buildProxyConfig('velocity', reordered, desired({ members })) as string;
		expect(velocity(without).servers.try).toEqual(['hub']);
		expect(velocity(without).servers.survival).toBe('127.0.0.1:25567');
	});

	it('keeps entries the user added by hand, listed after the backends', () => {
		const text = `config-version = "2.7"
bind = "0.0.0.0:25565"

[servers]
friend = "example.com:25565"
try = ["friend"]

[forced-hosts]
"friend.example.com" = ["friend"]
`;
		const config = velocity(buildProxyConfig('velocity', text, desired()) as string);

		expect(config.servers.friend).toBe('example.com:25565');
		expect(config.servers.try).toEqual(['hub', 'survival', 'friend']);
		expect(config['forced-hosts']).toEqual({ 'friend.example.com': ['friend'] });
	});

	it('drops a removed backend from the servers, the try list and forced hosts', () => {
		const joined = (buildProxyConfig('velocity', VELOCITY, desired()) as string).replace(
			'[forced-hosts]',
			'[forced-hosts]\n"pvp.example.com" = ["survival"]\n"all.example.com" = ["survival", "hub"]',
		);
		const next = buildProxyConfig(
			'velocity',
			joined,
			desired({ members: [desired().members[0]], removed: ['survival'] }),
		) as string;
		const config = velocity(next);

		expect(config.servers).toEqual({ hub: '127.0.0.1:25566', try: ['hub'] });
		expect(config['forced-hosts']).toEqual({ 'all.example.com': ['hub'] });

		// Cleaning up after a removal touches nothing else.
		const cleaned = buildProxyConfig('velocity', joined, desired({ port: 30000, removed: ['survival'] , members: []}), true) as string;
		expect(velocity(cleaned).bind).toBe('0.0.0.0:25565');
		expect(velocity(cleaned).servers).toEqual({ hub: '127.0.0.1:25566', try: ['hub'] });
	});

	it('changes the port and keeps the bind address', () => {
		const text = VELOCITY.replace('0.0.0.0:25565', '192.168.1.10:25565');
		const next = buildProxyConfig('velocity', text, desired({ port: 25590 })) as string;
		expect(velocity(next).bind).toBe('192.168.1.10:25590');
	});

	it('writes a config Velocity accepts when there is none yet', () => {
		const next = buildProxyConfig('velocity', null, desired()) as string;
		const config = velocity(next);
		expect(config).toMatchObject({
			'config-version': '2.7',
			bind: '0.0.0.0:25565',
			'player-info-forwarding-mode': 'modern',
			'forced-hosts': {},
		});
		expect(config.servers.try).toEqual(['hub', 'survival']);
		expect(buildProxyConfig('velocity', null, desired(), true)).toBeNull();
	});

	it('refuses to rewrite a file it cannot parse', () => {
		expect(() => buildProxyConfig('velocity', 'bind = "0.0.0.0', desired())).toThrow();
	});
});

describe('BungeeCord config.yml', () => {
	it('reads the listener and the servers', () => {
		expect(readProxyConfig('bungeecord', BUNGEE)).toEqual({
			exists: true,
			port: 25577,
			onlineMode: true,
			servers: [{ name: 'lobby', address: 'localhost:25565' }],
			tryOrder: ['lobby'],
		});
	});

	it('writes the backends, their order, the port and forwarding, keeping comments', () => {
		const next = buildProxyConfig('bungeecord', BUNGEE, desired()) as string;
		const config = readProxyConfig('bungeecord', next);

		expect(config.servers).toEqual([
			{ name: 'hub', address: '127.0.0.1:25566' },
			{ name: 'survival', address: '127.0.0.1:25567' },
		]);
		expect(config.tryOrder).toEqual(['hub', 'survival']);
		expect(config.port).toBe(25565);
		expect(next).toContain('ip_forward: true');
		expect(next).toContain('# Proxy settings');
		expect(next).toContain('# the public address');
		expect(next).toContain("motd: '&1Another Bungee server'");
		expect(next).toContain('server_connect_timeout: 5000');
		expect(buildProxyConfig('bungeecord', next, desired())).toBeNull();
	});

	it('drops a removed backend and its forced host, whatever its case', () => {
		const joined = (buildProxyConfig('bungeecord', BUNGEE, desired()) as string).replace(
			'pvp.md-5.net: pvp',
			'pvp.md-5.net: Survival',
		);
		const next = buildProxyConfig(
			'bungeecord',
			joined,
			desired({ members: [desired().members[0]], removed: ['survival'] }),
		) as string;

		expect(readProxyConfig('bungeecord', next).servers).toEqual([{ name: 'hub', address: '127.0.0.1:25566' }]);
		expect(readProxyConfig('bungeecord', next).tryOrder).toEqual(['hub']);
		expect(next).not.toContain('pvp.md-5.net');
	});

	it('never leaves the priorities empty while there are servers', () => {
		const members = desired().members.map((member) => ({ ...member, inTry: false }));
		const next = buildProxyConfig('bungeecord', BUNGEE, desired({ members })) as string;
		expect(readProxyConfig('bungeecord', next).tryOrder).toEqual(['hub']);
	});

	it('writes a new config when there is none yet', () => {
		const next = buildProxyConfig('bungeecord', null, desired()) as string;
		expect(readProxyConfig('bungeecord', next)).toMatchObject({
			port: 25565,
			onlineMode: true,
			tryOrder: ['hub', 'survival'],
		});
		expect(next).toContain('ip_forward: true');
	});
});

describe('mergeTryOrder', () => {
	it('puts new backends after the ones already listed', () => {
		const members = new Set(['a', 'b']);
		expect(mergeTryOrder(['own', 'a', 'other'], ['a', 'b'], members, () => true)).toEqual([
			'own',
			'a',
			'b',
			'other',
		]);
	});
});
