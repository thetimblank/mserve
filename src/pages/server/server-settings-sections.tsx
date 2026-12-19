/** The sections of the server settings page: what each one is called, searched by and renders. */

import React from 'react';
import { Link2Off, Trash } from 'lucide-react';
import { GeneralSettingsSection } from '@/components/edit-server-settings/general-section';
import { JavaProviderSettingsSection } from '@/components/edit-server-settings/java-provider-section';
import { LocationSettingsSection } from '@/components/edit-server-settings/location-section';
import { SleepModeSettingsSection } from '@/components/edit-server-settings/sleep-mode-section';
import { TelemetryRconSettingsSection } from '@/components/edit-server-settings/telemetry-rcon-section';
import SecuritySettingsSection from './security/security-settings-section';
import ServerConfigFileEditor from '@/components/server-config-file-editor';
import { NetworkSettingsSection } from './network-settings-section';
import { ServerListSettingsSection } from './server-list-settings-section';
import { type SettingsSection } from '@/components/settings/settings-layout';
import { SettingsRow, SettingsRows } from '@/components/settings/settings-row';
import { Button } from '@/components/ui/button';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
	AlertDialogTrigger,
} from '@/components/ui/alert-dialog';
import { isExperienceAtLeast, type ExperienceLevel } from '@/data/user';
import { isStoppedStatus, Server } from '@/data/servers';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';
import type { ProviderKind } from '@/lib/mserve-schema';
import { getServerProviderCapabilities } from '@/lib/server-provider-capabilities';
import {
	CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING,
	type ManagedServerConfigFileDefinition,
	type ManagedServerConfigFileKind,
	getManagedServerConfigFileKeywords,
} from '@/lib/server-config-files';

export type ServerSettingsPanelProps = {
	clearTerminalSession: () => void;
	server: Server;
	javaRuntimes: JavaRuntimeInfo[];
	isBusy: boolean;
	setIsBusy: React.Dispatch<React.SetStateAction<boolean>>;
	syncServerContents: () => Promise<void>;
};

type FormSectionId =
	| 'general'
	| 'server-list'
	| 'performance'
	| 'java-provider'
	| 'sleep'
	| 'security'
	| 'telemetry-rcon'
	| 'network'
	| 'location';

export type SectionId = FormSectionId | 'danger-zone' | ManagedServerConfigFileKind;

export type SectionProps = ServerSettingsPanelProps & {
	/** The server isn't stopped (or the page is busy): the sections that need it stopped are locked. */
	isLocked: boolean;
	onRemoveServer: () => Promise<void>;
	onDeleteServer: () => Promise<void>;
	onConfigFilesChanged: () => Promise<void>;
};

type GroupId = 'server' | 'config-files' | 'danger';

export type SectionConfig = Omit<SettingsSection, 'id' | 'group' | 'render'> & {
	id: SectionId;
	group: GroupId;
	render: (props: SectionProps) => React.ReactNode;
};

// Granular "General" categories. Each renders a slice of the shared
// EditServerSettingsProvider so edits + the single save flow are shared.
export const GENERAL_SECTION: SectionConfig = {
	id: 'general',
	group: 'server',
	title: 'General',
	description: 'Name, memory, crash recovery, and the server jar.',
	keywords: [
		'name',
		'rename',
		'title',
		'general',
		'ram',
		'memory',
		'xmx',
		'xms',
		'performance',
		'heap',
		'auto restart',
		'crash',
		'jar',
		'download',
		'swap',
		'update',
		'upgrade',
		'build',
		'version',
		'sync',
		'mserve.json',
	],
	render: () => <GeneralSettingsSection />,
};

export const SERVER_LIST_SECTION: SectionConfig = {
	id: 'server-list',
	group: 'server',
	title: 'Server List',
	description: 'The message and icon players see in their multiplayer server list.',
	keywords: [
		'motd',
		'message',
		'server list',
		'multiplayer',
		'description',
		'icon',
		'server-icon',
		'favicon',
		'logo',
		'image',
		'picture',
	],
	render: (props) => (
		<ServerListSettingsSection
			server={props.server}
			disabled={
				isSectionLockedWhileRunning('server-list', getServerProviderCapabilities(props.server.provider).kind)
					? props.isLocked
					: props.isBusy
			}
			onPropertiesSaved={props.onConfigFilesChanged}
		/>
	),
};

export const SLEEP_SECTION: SectionConfig = {
	id: 'sleep',
	group: 'server',
	title: 'Sleep Mode',
	description: 'Sleep an idle server and wake it automatically when a player joins.',
	keywords: ['sleep', 'idle', 'wake', 'lazymc', 'power', 'motd', 'afk', 'auto stop', 'hibernate'],
	render: () => <SleepModeSettingsSection />,
};

export const SECURITY_SECTION: SectionConfig = {
	id: 'security',
	group: 'server',
	title: 'Security',
	description: 'A quick audit of this server’s exposure and bot-attack surface, with one-click hardening.',
	keywords: [
		'security',
		'bot',
		'ddos',
		'whitelist',
		'online mode',
		'rcon',
		'protection',
		'audit',
		'anti-bot',
		'antibot',
		'anti-cheat',
		'anticheat',
		'cheat',
		'hack',
		'permissions',
		'plugins',
		'harden',
		'exploit',
	],
	render: (props) => <SecuritySettingsSection server={props.server} />,
};

export const JAVA_PROVIDER_SECTION: SectionConfig = {
	id: 'java-provider',
	group: 'server',
	title: 'Java & Provider',
	description: 'The Java runtime and launch flags this server runs with, and its provider metadata.',
	keywords: [
		'java',
		'jdk',
		'runtime',
		'flags',
		'nogui',
		'installation',
		'start command',
		'provider',
		'version',
		'metadata',
		'jdk versions',
		'download url',
		'stable',
	],
	render: () => <JavaProviderSettingsSection />,
};

/** `showRcon` is off for proxies, which have no RCON. */
export const getTelemetryRconSection = (showRcon: boolean): SectionConfig => ({
	id: 'telemetry-rcon',
	group: 'server',
	title: showRcon ? 'Telemetry & RCON' : 'Telemetry',
	description: showRcon
		? 'Which telemetry mserve collects, and the remote console it uses for TPS, the players panel, and reconnecting to a running server.'
		: 'Which telemetry mserve collects.',
	keywords: [
		'telemetry',
		'tps',
		'polling',
		'host',
		'port',
		'metrics',
		...(showRcon
			? ['rcon', 'remote console', 'enable-rcon', 'rcon.port', 'rcon.password', 'players']
			: []),
	],
	render: (props) => (
		<TelemetryRconSettingsSection server={props.server} disabled={props.isBusy} showRcon={showRcon} />
	),
});

export const NETWORK_SECTION: SectionConfig = {
	id: 'network',
	group: 'server',
	title: 'Network',
	description: 'How players reach this server from outside your home network: a tunnel or router forwarding.',
	keywords: [
		'network',
		'tunnel',
		'playit',
		'public',
		'internet',
		'expose',
		'claim',
		'address',
		'upnp',
		'router',
		'router forwarding',
		'nat',
		'port forward',
		'public ip',
		'external',
		'remote',
	],
	render: (props) => <NetworkSettingsSection server={props.server} />,
};

export const LOCATION_SECTION: SectionConfig = {
	id: 'location',
	group: 'server',
	title: 'Location',
	description: 'Move the server to a new directory.',
	keywords: ['move', 'location', 'directory', 'path', 'folder'],
	render: () => <LocationSettingsSection />,
};

export const DANGER_ZONE_SECTION: SectionConfig = {
	id: 'danger-zone',
	group: 'danger',
	title: 'Danger Zone',
	tone: 'destructive',
	description: 'Remove the server from mserve or send its files to the recycle bin.',
	keywords: ['delete', 'remove', 'trash', 'danger', 'recycle', 'wipe', 'destroy'],
	render: (props) => <DangerZoneSection {...props} />,
};

// Sections that must be locked while the server is not offline. The settings
// form, the RCON toggle and server.properties stay editable while it runs: their
// saves are staged and apply on the next start. whitelist.json saves live.
export const LOCKED_SECTION_IDS: ReadonlySet<SectionId> = new Set<SectionId>([
	'location',
	...CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING,
	'danger-zone',
]);

/**
 * Whether a section is locked while the server isn't stopped. A proxy's Server
 * list message lives in velocity.toml or config.yml, which can't be staged yet.
 */
export const isSectionLockedWhileRunning = (id: SectionId, providerKind: ProviderKind): boolean =>
	LOCKED_SECTION_IDS.has(id) || (id === 'server-list' && providerKind === 'proxy');

export const getConfigFileSection = (definition: ManagedServerConfigFileDefinition): SectionConfig => ({
	id: definition.kind,
	group: 'config-files',
	title: definition.title,
	description: definition.description,
	keywords: getManagedServerConfigFileKeywords(definition),
	render: (props) => (
		<ServerConfigFileEditor
			serverDirectory={props.server.directory}
			definition={definition}
			disabled={
				LOCKED_SECTION_IDS.has(definition.kind)
					? props.isLocked
					: props.isBusy && definition.kind === 'server-properties'
			}
			onSaved={props.onConfigFilesChanged}
		/>
	),
});

const DangerZoneSection: React.FC<SectionProps> = ({ server, isBusy, onRemoveServer, onDeleteServer }) => {
	const disabled = isBusy || !isStoppedStatus(server.status);

	return (
		<SettingsRows>
			<SettingsRow
				title='Remove from mserve'
				description='Forget this server in mserve. Its files and mserve.json stay on disk, so you can import it again later.'
				control={
					<AlertDialog>
						<AlertDialogTrigger asChild>
							<Button disabled={disabled} variant='destructive-secondary'>
								<Link2Off />
								<span>Remove Server</span>
							</Button>
						</AlertDialogTrigger>
						<AlertDialogContent>
							<AlertDialogHeader>
								<AlertDialogTitle>Are you sure?</AlertDialogTitle>
								<AlertDialogDescription>
									This will remove the server from the MSERVE app. It will lose the data associated
									with the app. However, it will NOT delete any files and it will NOT remove
									mserve.json. You can always import the server again.
								</AlertDialogDescription>
							</AlertDialogHeader>
							<AlertDialogFooter>
								<AlertDialogCancel>Cancel</AlertDialogCancel>
								<AlertDialogAction variant='destructive' onClick={onRemoveServer} className='capitalize'>
									Remove Server
								</AlertDialogAction>
							</AlertDialogFooter>
						</AlertDialogContent>
					</AlertDialog>
				}
			/>

			<SettingsRow
				title='Delete server'
				tone='destructive'
				description='Move the whole server folder, including worlds and backups, to the recycle bin.'
				control={
					<AlertDialog>
						<AlertDialogTrigger asChild>
							<Button disabled={disabled} variant='destructive'>
								<Trash />
								<span>Delete Server</span>
							</Button>
						</AlertDialogTrigger>
						<AlertDialogContent>
							<AlertDialogHeader>
								<AlertDialogTitle>Are you sure?</AlertDialogTitle>
								<AlertDialogDescription>
									This will move the server to the recycling bin.
								</AlertDialogDescription>
							</AlertDialogHeader>
							<AlertDialogFooter>
								<AlertDialogCancel>Cancel</AlertDialogCancel>
								<AlertDialogAction variant='destructive' className='capitalize' onClick={onDeleteServer}>
									Delete Server
								</AlertDialogAction>
							</AlertDialogFooter>
						</AlertDialogContent>
					</AlertDialog>
				}
			/>
		</SettingsRows>
	);
};

/**
 * Hashes of sections that were merged or renamed, so old deep links and
 * bookmarks still land on the right page.
 */
export const LEGACY_SECTION_HASHES: Readonly<Record<string, SectionId>> = {
	'provider-telemetry': 'telemetry-rcon',
	rcon: 'telemetry-rcon',
	tunnel: 'network',
	upnp: 'network',
	'router-forwarding': 'network',
	java: 'java-provider',
};

/** The sections listed before the config files, per server kind and experience tier. */
export const getBaseSections = (
	providerKind: ProviderKind,
	experienceLevel: ExperienceLevel,
): SectionConfig[] => {
	const isProxy = providerKind === 'proxy';
	const sections: SectionConfig[] = [GENERAL_SECTION, SERVER_LIST_SECTION, JAVA_PROVIDER_SECTION];
	// Sleep mode wakes a server from its own port and the security audit reads
	// server.properties; proxies (velocity.toml, member orchestration) get
	// neither in v1.
	if (!isProxy) sections.push(SLEEP_SECTION, SECURITY_SECTION);
	// Proxies have no RCON, so only the telemetry half shows for them.
	if (isExperienceAtLeast(experienceLevel, 'standard')) sections.push(getTelemetryRconSection(!isProxy));
	sections.push(NETWORK_SECTION);
	if (experienceLevel === 'advanced') sections.push(LOCATION_SECTION);
	return sections;
};
