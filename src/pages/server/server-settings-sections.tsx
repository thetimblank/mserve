/** The sections of the server settings page: what each one is called, searched by and renders. */

import React from 'react';
import { Link2Off, Trash } from 'lucide-react';
import { GeneralSettingsSection } from '@/components/edit-server-settings/general-section';
import { JavaSettingsSection } from '@/components/edit-server-settings/java-section';
import { LocationSettingsSection } from '@/components/edit-server-settings/location-section';
import { ProviderTelemetrySettingsSection } from '@/components/edit-server-settings/provider-telemetry-section';
import { SleepModeSettingsSection } from '@/components/edit-server-settings/sleep-mode-section';
import SecuritySettingsSection from './security/security-settings-section';
import ServerConfigFileEditor from '@/components/server-config-file-editor';
import { TunnelSettingsSection } from './tunnel-settings-section';
import { UpnpSettingsSection } from './upnp-settings-section';
import { RconSettingsSection } from './rcon-settings-section';
import { ServerListSettingsSection } from './server-list-settings-section';
import { HelpButton } from '@/components/help/help-button';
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
import { isStoppedStatus, Server } from '@/data/servers';
import type { JavaRuntimeInfo } from '@/lib/java-runtime-service';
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
	| 'java'
	| 'sleep'
	| 'security'
	| 'provider-telemetry'
	| 'rcon'
	| 'tunnel'
	| 'router-forwarding'
	| 'location';

export type SectionId = FormSectionId | 'danger-zone' | ManagedServerConfigFileKind;

export type SectionProps = ServerSettingsPanelProps & {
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
			disabled={props.isLocked}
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

export const JAVA_SECTION: SectionConfig = {
	id: 'java',
	group: 'server',
	title: 'Java',
	description: 'The Java runtime this server runs on.',
	keywords: ['java', 'jdk', 'runtime', 'flags', 'nogui', 'installation'],
	render: () => <JavaSettingsSection />,
};

export const PROVIDER_TELEMETRY_SECTION: SectionConfig = {
	id: 'provider-telemetry',
	group: 'server',
	title: 'Provider & Telemetry',
	description: 'Provider metadata and which telemetry mserve collects.',
	keywords: ['provider', 'telemetry', 'tps', 'version', 'host', 'port', 'metadata'],
	render: () => <ProviderTelemetrySettingsSection />,
};

export const RCON_SECTION: SectionConfig = {
	id: 'rcon',
	group: 'server',
	title: 'RCON',
	description: 'The remote console mserve uses for TPS, the players panel, and reconnecting to a running server.',
	keywords: ['rcon', 'remote console', 'enable-rcon', 'rcon.port', 'rcon.password', 'tps', 'telemetry', 'players'],
	render: (props) => <RconSettingsSection server={props.server} disabled={props.isLocked} />,
};

export const TUNNEL_SECTION: SectionConfig = {
	id: 'tunnel',
	group: 'server',
	title: 'Tunnel',
	titleAddon: <HelpButton topic='tunneling' />,
	description:
		'Make this server reachable from anywhere over the internet (no port forwarding) using a free, persistent playit.gg address.',
	keywords: [
		'tunnel',
		'playit',
		'public',
		'internet',
		'expose',
		'claim',
		'address',
		'port forward',
		'external',
		'remote',
	],
	render: (props) => <TunnelSettingsSection server={props.server} />,
};

export const UPNP_SECTION: SectionConfig = {
	id: 'router-forwarding',
	group: 'server',
	title: 'Router forwarding',
	description: "Have mserve forward this server's port on your router (UPnP) while it runs.",
	keywords: ['upnp', 'port forward', 'router', 'nat', 'public', 'internet', 'public ip', 'external', 'remote'],
	render: (props) => <UpnpSettingsSection server={props.server} />,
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

// Sections that must be locked while the server is not offline. whitelist.json is
// intentionally editable while the server is running.
export const LOCKED_SECTION_IDS: ReadonlySet<SectionId> = new Set<SectionId>([
	'general',
	'server-list',
	'java',
	'provider-telemetry',
	// A live run keeps the RCON link it started with.
	'rcon',
	'location',
	...CONFIG_FILE_KINDS_LOCKED_WHILE_RUNNING,
	'danger-zone',
]);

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
			disabled={props.isLocked && LOCKED_SECTION_IDS.has(definition.kind)}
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
