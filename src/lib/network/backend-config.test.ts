import { describe, expect, it } from 'vitest';

import type { Provider } from '@/lib/mserve-schema';
import {
	captureOriginal,
	getForwardingProblem,
	NO_BACKEND_FILES,
	planBackendJoin,
	planBackendRestore,
	type BackendFiles,
	type FileEdit,
} from './backend-config';

const PROPERTIES = `#Minecraft server properties
motd=Hello
server-port=25565
online-mode=true
server-ip=
`;

const SPIGOT = `# This is the main configuration file for Spigot.
# Comments survive.

settings:
  debug: false
  bungeecord: false
  netty-threads: 4
messages:
  restart: Server is restarting
config-version: 12
`;

const PAPER_GLOBAL = `# This is the global configuration file for Paper.
_version: 29
proxies:
  bungee-cord:
    online-mode: true
  proxy-protocol: false
  velocity:
    enabled: false
    online-mode: true
    secret: ''
timings:
  enabled: false
`;

const server = (name: string, version = '1.21.4') => ({
	provider: { name, minecraft_version: version } as Provider,
});

const files = (over: Partial<BackendFiles> = {}): BackendFiles => ({
	...NO_BACKEND_FILES,
	properties: PROPERTIES,
	spigot: SPIGOT,
	paperGlobal: PAPER_GLOBAL,
	checkedPort: 25565,
	...over,
});

const member = { host: '127.0.0.1', port: 25566 };
const velocity = { proxy: 'velocity' as const, proxyOnlineMode: true, secret: 's3cret' };
const bungee = { proxy: 'bungeecord' as const, proxyOnlineMode: true, secret: 's3cret' };

const apply = (start: BackendFiles, edits: FileEdit[]): BackendFiles => {
	const next = { ...start };
	for (const edit of edits) {
		if (edit.target === 'server.properties') next.properties = edit.after;
		if (edit.target === 'spigot.yml') next.spigot = edit.after;
		if (edit.target === 'config/paper-global.yml') next.paperGlobal = edit.after;
		if (edit.target === 'paper.yml') next.paper = edit.after;
		if (edit.target === 'telemetry_port') next.checkedPort = Number(edit.after);
	}
	return next;
};

describe('planBackendJoin', () => {
	it('puts a Paper server behind Velocity and keeps the rest of its files', () => {
		const edits = planBackendJoin(server('paper'), member, files(), velocity);
		const after = apply(files(), edits);

		expect(edits.map((edit) => edit.target)).toEqual([
			'server.properties',
			'config/paper-global.yml',
			'telemetry_port',
		]);
		expect(after.properties).toBe(
			PROPERTIES.replace('server-port=25565', 'server-port=25566')
				.replace('online-mode=true', 'online-mode=false')
				.replace('server-ip=', 'server-ip=127.0.0.1'),
		);
		expect(after.paperGlobal).toBe(
			PAPER_GLOBAL.replace('enabled: false\n    online-mode', 'enabled: true\n    online-mode').replace(
				"secret: ''",
				"secret: 's3cret'",
			),
		);
		expect(planBackendJoin(server('paper'), member, after, velocity)).toEqual([]);
	});

	it('turns on BungeeCord forwarding in spigot.yml, with Velocity forwarding off', () => {
		const start = files({ paperGlobal: PAPER_GLOBAL.replace('enabled: false\n    online-mode', 'enabled: true\n    online-mode') });
		const after = apply(start, planBackendJoin(server('paper'), member, start, bungee));

		expect(after.spigot).toBe(SPIGOT.replace('bungeecord: false', 'bungeecord: true'));
		expect(after.paperGlobal).toBe(PAPER_GLOBAL);
		expect(planBackendJoin(server('paper'), member, after, bungee)).toEqual([]);
	});

	it("tells Paper the proxy doesn't check accounts when it doesn't", () => {
		const after = apply(
			files(),
			planBackendJoin(server('paper'), member, files(), { ...bungee, proxyOnlineMode: false }),
		);
		expect(after.paperGlobal).toContain('bungee-cord:\n    online-mode: false');
	});

	it('uses paper.yml before 1.19', () => {
		const start = files({ paperGlobal: null });
		const edits = planBackendJoin(server('paper', '1.18.2'), member, start, velocity);
		expect(edits.map((edit) => edit.target)).toContain('paper.yml');
		expect(apply(start, edits).paper).toContain('velocity-support:\n    enabled: true');
	});

	it('writes no forwarding config for software that has none', () => {
		const edits = planBackendJoin(server('vanilla'), member, files({ spigot: null, paperGlobal: null }), velocity);
		expect(edits.map((edit) => edit.target)).toEqual(['server.properties', 'telemetry_port']);
	});

	it('keeps server-ip for a backend on another address', () => {
		const [properties] = planBackendJoin(server('vanilla'), { host: '10.0.0.5', port: 25566 }, files(), velocity);
		expect(properties.after).toContain('server-ip=\n');
	});
});

describe('planBackendRestore', () => {
	const joined = () => apply(files(), planBackendJoin(server('paper'), member, files(), velocity));

	it('gives back account checks, address, port and forwarding', () => {
		const original = captureOriginal(files(), 25565);
		expect(original).toEqual({ onlineMode: true, serverIp: '', port: 25565 });

		const after = apply(joined(), planBackendRestore(server('paper'), original, 25565, joined()));
		expect(after.properties).toBe(PROPERTIES);
		expect(after.paperGlobal).toContain('enabled: false\n    online-mode');
		expect(after.checkedPort).toBe(25565);
	});

	it('turns account checks on when the earlier values are unknown, and keeps the port', () => {
		const after = apply(joined(), planBackendRestore(server('paper'), null, null, joined()));
		expect(after.properties).toContain('online-mode=true');
		expect(after.properties).toContain('server-ip=\n');
		expect(after.properties).toContain('server-port=25566');
		expect(after.checkedPort).toBe(25566);
	});

	it('turns BungeeCord forwarding off', () => {
		const behind = apply(files(), planBackendJoin(server('spigot'), member, files(), bungee));
		const after = apply(behind, planBackendRestore(server('spigot'), null, null, behind));
		expect(after.spigot).toBe(SPIGOT);
	});

	it('does not take the values of a server that was already behind a proxy as its own', () => {
		expect(captureOriginal(joined(), 25566)).toBeNull();
	});
});

describe('getForwardingProblem', () => {
	const named = (name: string, version?: string) => ({ name: 'Box', ...server(name, version) });

	it('warns about software the proxy cannot forward to', () => {
		expect(getForwardingProblem('velocity', named('paper'))).toBeNull();
		expect(getForwardingProblem('velocity', named('spigot'))).toContain("can't take Velocity");
		expect(getForwardingProblem('velocity', named('paper', '1.12.2'))).toContain("can't take Velocity");
		expect(getForwardingProblem('bungeecord', named('spigot'))).toBeNull();
		expect(getForwardingProblem('bungeecord', named('vanilla'))).toContain("can't take BungeeCord");
	});
});
