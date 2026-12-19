import type { ProviderKind, ProviderName } from '@/lib/mserve-schema';
import { type ExperienceLevel, isExperienceAtLeast } from '@/data/user';

type ManagedConfigFileFormat = 'json' | 'properties' | 'yaml' | 'toml';

type ManagedConfigPropertyType = 'boolean' | 'number' | 'string' | 'enum' | 'list' | 'map';

type ManagedConfigPropertyOption = {
	label: string;
	value: string;
	/** The numeric id pre-1.14 servers write (and still accept) for this option. */
	legacyValue?: string;
};

export type ManagedConfigPropertyDefinition = {
	key: string;
	/** The TOML table the key lives in, when it isn't a top-level key. */
	table?: string;
	label: string;
	description: string;
	network?: boolean;
	type: ManagedConfigPropertyType;
	options?: ManagedConfigPropertyOption[];
	unitLabel?: string;
	multiline?: boolean;
	defaultValue?: string | number | boolean | string[] | Record<string, unknown>;
};

export type ManagedServerConfigFileKind =
	| 'server-properties'
	| 'ops-json'
	| 'whitelist-json'
	| 'banned-ips-json'
	| 'banned-players-json'
	| 'bukkit-yml'
	| 'help-yml'
	| 'commands-yml'
	| 'spigot-yml'
	| 'velocity-toml';

export type ManagedServerConfigFileDefinition = {
	kind: ManagedServerConfigFileKind;
	fileName: string;
	title: string;
	description: string;
	providerKinds: ProviderKind[];
	/** Narrows `providerKinds` to specific providers (velocity.toml isn't BungeeCord's). */
	providerNames?: ProviderName[];
	format: ManagedConfigFileFormat;
	keywords: string[];
	featuredProperties: ManagedConfigPropertyDefinition[];
	networkingDisclaimer?: boolean;
};

export type ManagedConfigFileStatus = {
	fileName: string;
	exists: boolean;
};

export type ManagedConfigFileReadPayload = {
	directory: string;
	fileName: string;
};

export type ManagedConfigFileWritePayload = ManagedConfigFileReadPayload & {
	content: string;
	loadedContent: string | null;
};

export type ManagedConfigFileReadResult = {
	fileName: string;
	content: string;
	/** Set by a save when the file was written but the running server did not reload it. */
	warning?: string | null;
	/** Set by a save that was staged for the next start (the server's JVM was running). */
	staged?: boolean;
};

const SERVER_NETWORKING_DISCLAIMER = true;

const SERVER_PROPERTIES_FEATURED_PROPERTIES: ManagedConfigPropertyDefinition[] = [
	{
		key: 'motd',
		label: 'MOTD',
		// A plain field with the stored, escaped text. The editor with a preview
		// lives in the Server List settings.
		description:
			'Message shown in the multiplayer server list, as stored in the file (codes and escapes included). Edit it with a preview under Server List.',
		type: 'string',
		defaultValue: 'A Minecraft Server',
	},
	{
		key: 'spawn-protection',
		label: 'Spawn protection',
		description: 'Spawn protection radius around the world spawn point.',
		type: 'number',
		unitLabel: 'Blocks',
		defaultValue: 16,
	},
	{
		key: 'white-list',
		label: 'Whitelist',
		description: 'Require players to be whitelisted before they can join.',
		type: 'boolean',
		defaultValue: false,
	},
	{
		key: 'view-distance',
		label: 'View distance',
		description: 'Chunk view distance used by the server.',
		type: 'number',
		unitLabel: 'Chunks',
		defaultValue: 10,
	},
	{
		key: 'max-players',
		label: 'Max players',
		description: 'Maximum number of players allowed online.',
		type: 'number',
		unitLabel: 'Players',
		defaultValue: 20,
	},
	{
		key: 'gamemode',
		label: 'Gamemode',
		description: 'Default gamemode assigned to new players.',
		type: 'enum',
		options: [
			{ label: 'Survival', value: 'survival', legacyValue: '0' },
			{ label: 'Creative', value: 'creative', legacyValue: '1' },
			{ label: 'Adventure', value: 'adventure', legacyValue: '2' },
			{ label: 'Spectator', value: 'spectator', legacyValue: '3' },
		],
		defaultValue: 'survival',
	},
	{
		key: 'difficulty',
		label: 'Difficulty',
		description: 'World difficulty setting used by the server.',
		type: 'enum',
		options: [
			{ label: 'Peaceful', value: 'peaceful', legacyValue: '0' },
			{ label: 'Easy', value: 'easy', legacyValue: '1' },
			{ label: 'Normal', value: 'normal', legacyValue: '2' },
			{ label: 'Hard', value: 'hard', legacyValue: '3' },
		],
		defaultValue: 'easy',
	},
	{
		key: 'server-port',
		label: 'Server port',
		description: 'Port the server listens on for player connections.',
		type: 'number',
		unitLabel: 'Port',
		defaultValue: 25565,
		network: true,
	},
	{
		key: 'server-ip',
		label: 'Server IP',
		description: 'Optional bind address for the server socket.',
		type: 'string',
		defaultValue: '',
		network: true,
	},
	{
		key: 'online-mode',
		label: 'Online mode',
		description: 'Authenticate players with Mojang.',
		type: 'boolean',
		defaultValue: true,
		network: true,
	},
];

const VELOCITY_FEATURED_PROPERTIES: ManagedConfigPropertyDefinition[] = [
	{
		key: 'motd',
		label: 'MOTD',
		// Multiline because the TOML string can hold a real line break, which a
		// one-line field would flatten.
		description:
			'Message shown in the proxy server list, in MiniMessage format as stored in the file. Edit it with a preview under Server List.',
		type: 'string',
		multiline: true,
		defaultValue: '<#09add3>A Velocity Server',
	},
	{
		key: 'show-max-players',
		label: 'Show max players',
		description: 'Maximum player count shown to clients in the server list.',
		type: 'number',
		unitLabel: 'Players',
		defaultValue: 500,
	},
	{
		key: 'log-player-connections',
		table: 'advanced',
		label: 'Log player connections',
		description: 'Log player connections, server switches, and disconnects.',
		type: 'boolean',
		defaultValue: true,
	},
	{
		key: 'log-command-executions',
		table: 'advanced',
		label: 'Log command executions',
		description: 'Log commands run by players on the proxy.',
		type: 'boolean',
		defaultValue: false,
	},
	{
		key: 'bind',
		label: 'Bind',
		description: 'IP address and port the proxy accepts connections on.',
		type: 'string',
		defaultValue: '0.0.0.0:25565',
		network: true,
	},
	{
		key: 'online-mode',
		label: 'Online mode',
		description: 'Authenticate players with Mojang.',
		type: 'boolean',
		defaultValue: true,
		network: true,
	},
	{
		key: 'servers',
		label: 'Servers',
		description: 'Backend server table used by the proxy for named servers.',
		type: 'map',
		multiline: true,
		defaultValue: {},
		network: true,
	},
	{
		key: 'try',
		table: 'servers',
		label: 'Try order',
		description: 'Ordered fallback server list used when a player connects or fails over.',
		type: 'list',
		multiline: true,
		defaultValue: [],
		network: true,
	},
];

const MANAGED_SERVER_CONFIG_FILE_DEFINITIONS: ManagedServerConfigFileDefinition[] = [
	{
		kind: 'server-properties',
		fileName: 'server.properties',
		title: 'server.properties',
		description: 'Canonical server configuration for the running server software.',
		providerKinds: ['plugin', 'vanilla', 'modded'],
		format: 'properties',
		keywords: [
			'motd',
			'spawn protection',
			'white list',
			'view distance',
			'max players',
			'gamemode',
			'difficulty',
		],
		featuredProperties: SERVER_PROPERTIES_FEATURED_PROPERTIES,
		networkingDisclaimer: SERVER_NETWORKING_DISCLAIMER,
	},
	{
		kind: 'ops-json',
		fileName: 'ops.json',
		title: 'ops.json',
		description: 'Players with operator privileges.',
		providerKinds: ['plugin', 'vanilla', 'modded'],
		format: 'json',
		keywords: ['operators', 'ops', 'operators list'],
		featuredProperties: [],
	},
	{
		kind: 'whitelist-json',
		fileName: 'whitelist.json',
		title: 'whitelist.json',
		description: 'Players who can join while whitelist mode is enabled.',
		providerKinds: ['plugin', 'vanilla', 'modded'],
		format: 'json',
		keywords: ['whitelist', 'allowed players'],
		featuredProperties: [],
	},
	{
		kind: 'banned-ips-json',
		fileName: 'banned-ips.json',
		title: 'banned-ips.json',
		description: 'IP addresses that are blocked from joining the server.',
		providerKinds: ['plugin', 'vanilla', 'modded'],
		format: 'json',
		keywords: ['bans', 'blocked addresses', 'ip bans'],
		featuredProperties: [],
	},
	{
		kind: 'banned-players-json',
		fileName: 'banned-players.json',
		title: 'banned-players.json',
		description: 'Players that are banned from joining the server.',
		providerKinds: ['plugin', 'vanilla', 'modded'],
		format: 'json',
		keywords: ['bans', 'blocked players', 'player bans'],
		featuredProperties: [],
	},
	{
		kind: 'bukkit-yml',
		fileName: 'bukkit.yml',
		title: 'bukkit.yml',
		description: 'Bukkit compatibility settings.',
		providerKinds: ['plugin'],
		format: 'yaml',
		keywords: ['bukkit', 'paper', 'plugin'],
		featuredProperties: [],
	},
	{
		kind: 'help-yml',
		fileName: 'help.yml',
		title: 'help.yml',
		description: 'Help command configuration.',
		providerKinds: ['plugin'],
		format: 'yaml',
		keywords: ['help', 'commands', 'help command'],
		featuredProperties: [],
	},
	{
		kind: 'commands-yml',
		fileName: 'commands.yml',
		title: 'commands.yml',
		description: 'Command alias and override configuration.',
		providerKinds: ['plugin'],
		format: 'yaml',
		keywords: ['commands', 'aliases', 'command overrides'],
		featuredProperties: [],
	},
	{
		kind: 'spigot-yml',
		fileName: 'spigot.yml',
		title: 'spigot.yml',
		description: 'Spigot tuning and compatibility settings.',
		providerKinds: ['plugin'],
		format: 'yaml',
		keywords: ['spigot', 'performance', 'tuning'],
		featuredProperties: [],
	},
	{
		kind: 'velocity-toml',
		fileName: 'velocity.toml',
		title: 'velocity.toml',
		description: 'Main Velocity proxy configuration file.',
		providerKinds: ['proxy'],
		providerNames: ['velocity'],
		format: 'toml',
		keywords: ['motd', 'proxy', 'servers', 'forwarding', 'bind'],
		featuredProperties: VELOCITY_FEATURED_PROPERTIES,
		networkingDisclaimer: SERVER_NETWORKING_DISCLAIMER,
	},
];

export const getManagedServerConfigFileDefinitions = (providerKind: ProviderKind, providerName?: ProviderName) =>
	MANAGED_SERVER_CONFIG_FILE_DEFINITIONS.filter(
		(definition) =>
			definition.providerKinds.includes(providerKind) &&
			(!definition.providerNames || (providerName != null && definition.providerNames.includes(providerName))),
	);

export const getManagedServerConfigFileKeywords = (definition: ManagedServerConfigFileDefinition) =>
	Array.from(
		new Set([
			definition.fileName,
			definition.title,
			definition.format,
			...definition.keywords,
			...definition.featuredProperties.map((property) => property.key),
			...definition.featuredProperties.map((property) => property.label),
		]),
	);

/**
 * Config files whose editor is locked while the server runs: all but
 * whitelist.json and server.properties, matching what the backend refuses to
 * save. Most are only read at boot. The ops and ban lists are held in memory and
 * written back on the next `/op` or `/ban`, which would erase a saved edit, and
 * unlike whitelist.json (which mserve reloads after a save) the server has no
 * command to reload them. A server.properties save while the server runs is
 * staged and merged into the file key by key before the next start.
 */
export const CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING: readonly ManagedServerConfigFileKind[] = [
	'ops-json',
	'banned-ips-json',
	'banned-players-json',
	'bukkit-yml',
	'help-yml',
	'commands-yml',
	'spigot-yml',
	'velocity-toml',
];

const BEGINNER_CONFIG_FILE_KINDS = new Set<ManagedServerConfigFileKind>(['server-properties', 'velocity-toml']);

/**
 * Which config file editors an experience tier gets: beginners only edit the
 * featured fields of the main config (server.properties, or velocity.toml for a
 * proxy), YAML editors are advanced-only, and the rest (JSON lists) start at
 * standard.
 */
export const isConfigFileVisibleAtLevel = (
	definition: Pick<ManagedServerConfigFileDefinition, 'kind' | 'format'>,
	level: ExperienceLevel,
) => {
	if (!isExperienceAtLeast(level, 'standard')) return BEGINNER_CONFIG_FILE_KINDS.has(definition.kind);
	if (definition.format === 'yaml') return isExperienceAtLeast(level, 'advanced');
	return true;
};
