import { describe, expect, it } from 'vitest';
import { buildServerRunCommandPreview, isStopCommand, parseCustomFlagsInput } from './server-utils';
import { formatRamUsage } from './stats/stats-utils';

describe('parseCustomFlagsInput', () => {
	it.each([
		['--universe\nworlds\n--world\nworlds', ['--universe', 'worlds', '--world', 'worlds']],
		['--add-opens\na=b\n--add-opens\nc=d', ['--add-opens', 'a=b', '--add-opens', 'c=d']],
		['--world\nlobby\n--nogui\n--world\nlobby', ['--world', 'lobby', '--nogui']],
		['-XX:+UseG1GC\nnogui\n-XX:+UseG1GC\nnogui', ['-XX:+UseG1GC', 'nogui']],
		[' --nogui \r\n\r\n--port\n25570\n--nogui', ['--nogui', '--port', '25570']],
		['--world-dir worlds/main\n--world-dir worlds/main', ['--world-dir worlds/main']],
	])('drops repeats but keeps a value two flags share: %j (BUG-096)', (input, flags) => {
		expect(parseCustomFlagsInput(input)).toEqual(flags);
	});
});

describe('isStopCommand', () => {
	it('treats only a bare stop as a game-server shutdown', () => {
		expect(isStopCommand('stop')).toBe(true);
		expect(isStopCommand('/STOP ', 'paper')).toBe(true);
		expect(isStopCommand('stop now', 'paper')).toBe(false);
		expect(isStopCommand('end', 'paper')).toBe(false);
	});

	it('treats minecraft:stop as a shutdown on Bukkit-family servers (BUG-020)', () => {
		for (const provider of ['paper', 'spigot', 'purpur', 'folia'] as const) {
			expect(isStopCommand('minecraft:stop', provider)).toBe(true);
		}
		expect(isStopCommand(' /Minecraft:STOP ', 'paper')).toBe(true);
		expect(isStopCommand('//minecraft:stop', 'paper')).toBe(true);
		expect(isStopCommand('minecraft:stop now', 'paper')).toBe(false);
		expect(isStopCommand('bukkit:stop', 'paper')).toBe(false);
		expect(isStopCommand('minecraft:', 'paper')).toBe(false);
	});

	it('ignores minecraft:stop on vanilla, modded and proxy servers', () => {
		for (const provider of ['vanilla', 'fabric', 'forge', 'neoforge'] as const) {
			expect(isStopCommand('minecraft:stop', provider)).toBe(false);
		}
		expect(isStopCommand('minecraft:stop')).toBe(false);
		expect(isStopCommand('minecraft:end', 'bungeecord')).toBe(false);
	});

	it('ignores case, padding and leading slashes', () => {
		expect(isStopCommand('STOP', 'vanilla')).toBe(true);
		expect(isStopCommand('/ stop', 'vanilla')).toBe(true);
		expect(isStopCommand(' // Stop ', 'fabric')).toBe(true);
		expect(isStopCommand('/ END Maintenance', 'bungeecord')).toBe(true);
	});

	it('recognizes BungeeCord end, with an optional reason', () => {
		expect(isStopCommand('end', 'bungeecord')).toBe(true);
		expect(isStopCommand('end Maintenance', 'bungeecord')).toBe(true);
		expect(isStopCommand('stop', 'bungeecord')).toBe(false);
	});

	it('recognizes Velocity shutdown and its aliases', () => {
		expect(isStopCommand('shutdown', 'velocity')).toBe(true);
		expect(isStopCommand('end', 'velocity')).toBe(true);
		expect(isStopCommand('stop', 'velocity')).toBe(true);
		expect(isStopCommand('glist', 'velocity')).toBe(false);
	});
});

describe('buildServerRunCommandPreview', () => {
	it('reserves the whole fixed heap for manual RAM', () => {
		expect(buildServerRunCommandPreview({ ram: 4, file: 'paper.jar', java_executable: 'java' })).toBe(
			'java -Xmx4G -Xms4G -jar paper.jar',
		);
	});

	it('shows the elastic heap for auto RAM', () => {
		expect(
			buildServerRunCommandPreview({
				ram: 4,
				auto_heap: { initialGb: 0.75, capGb: 3 },
				file: 'paper.jar',
				custom_flags: ['--nogui'],
				java_executable: 'java',
			}),
		).toBe('java -Xmx3G -Xms768M -jar paper.jar --nogui');
	});

	it('puts JVM options before the jar and server arguments after it', () => {
		expect(
			buildServerRunCommandPreview({
				ram: 2,
				file: 'paper.jar',
				custom_flags: [
					'--nogui',
					'-XX:+UseZGC',
					'-Xmx12G',
					'--add-opens',
					'java.base/java.lang=ALL-UNNAMED',
					'-o',
					'false',
				],
				java_executable: 'java',
			}),
		).toBe(
			'java -Xmx2G -Xms2G -XX:+UseZGC --add-opens java.base/java.lang=ALL-UNNAMED -jar paper.jar --nogui -o false',
		);
	});
});

describe('formatRamUsage', () => {
	it('compares against the allocation only when there is a fixed one', () => {
		expect(formatRamUsage(1024 * 1048576, 2)).toBe('1024mb / 2048mb');
		expect(formatRamUsage(1024 * 1048576, null)).toBe('1024mb');
	});
});
