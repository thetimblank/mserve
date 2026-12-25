import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { useNavigate } from 'react-router-dom';
import { Lock } from 'lucide-react';
import { toast } from 'sonner';
import { EditServerSettingsProvider } from '@/components/edit-server-settings/context';
import { PendingDot } from '@/components/pending-settings/pending-badge';
import { PendingSettingsBanner } from '@/components/pending-settings/pending-settings-banner';
import {
	PendingSettingsProvider,
	usePendingSettings,
} from '@/components/pending-settings/pending-settings-context';
import { type SettingsGroup, type SettingsSection, SettingsLayout } from '@/components/settings/settings-layout';
import { useExperience } from '@/data/user';
import { canRestartStatus, isStoppedStatus, useServers } from '@/data/servers';
import { syncMserveJsonWithRepair } from '@/lib/mserve-sync';
import { mapSyncedConfigToServer } from '@/lib/mserve-server-mapper';
import { getServerProviderCapabilities } from '@/lib/server-provider-capabilities';
import {
	type ManagedConfigFileStatus,
	getManagedServerConfigFileDefinitions,
	isConfigFileVisibleAtLevel,
} from '@/lib/server-config-files';
import { getErrorMessage } from '@/lib/utils';
import {
	DANGER_ZONE_SECTION,
	getBaseSections,
	getConfigFileSection,
	isSectionLockedWhileRunning,
	LEGACY_SECTION_HASHES,
	type ServerSettingsPanelProps,
	type SectionId,
	type SectionProps,
} from './server-settings-sections';

const managedConfigFileStatusCache = new Map<string, ManagedConfigFileStatus[]>();

const LockedNotice: React.FC = () => (
	<div className='flex flex-col items-center px-6 pt-6 text-center'>
		<Lock className='mb-6 size-20' />
		<p className='mb-2 w-fit text-2xl font-bold backdrop-blur-[1px]'>
			Server must be offline to modify settings.
		</p>
		<p className='max-w-lg text-sm text-muted-foreground backdrop-blur-[2px]'>
			You can still inspect categories, but editing is disabled while the server is online or busy.
		</p>
	</div>
);

type PanelProps = ServerSettingsPanelProps & {
	/** Restarts the server, offered while changes wait for the next start. */
	onRestart?: () => void;
};

export default function ServerSettingsPanel(props: PanelProps) {
	return (
		<PendingSettingsProvider server={props.server}>
			<ServerSettingsPanelBody {...props} />
		</PendingSettingsProvider>
	);
}

function ServerSettingsPanelBody({
	clearTerminalSession,
	server,
	javaRuntimes,
	isBusy,
	setIsBusy,
	syncServerContents,
	onRestart,
}: PanelProps) {
	const navigate = useNavigate();
	const { refresh: refreshPending, pendingSectionIds } = usePendingSettings();
	const { removeServer, updateServer } = useServers();
	const experienceLevel = useExperience().level;
	const cacheKey = React.useMemo(() => server.directory.trim().toLowerCase(), [server.directory]);
	const [managedConfigFileStatuses, setManagedConfigFileStatuses] = React.useState<
		ManagedConfigFileStatus[]
	>([]);
	const [isScanningConfigFiles, setIsScanningConfigFiles] = React.useState(false);
	const providerKind = React.useMemo(
		() => getServerProviderCapabilities(server.provider).kind,
		[server.provider],
	);
	const providerName = server.provider.name;
	const managedConfigFileDefinitions = React.useMemo(
		() => getManagedServerConfigFileDefinitions(providerKind, providerName),
		[providerKind, providerName],
	);

	const refreshManagedConfigFiles = React.useCallback(async () => {
		setIsScanningConfigFiles(true);
		try {
			const files = await invoke<ManagedConfigFileStatus[]>('scan_managed_server_config_files', {
				directory: server.directory,
			});
			managedConfigFileStatusCache.set(cacheKey, files);
			setManagedConfigFileStatuses(files);
		} catch {
			managedConfigFileStatusCache.delete(cacheKey);
			setManagedConfigFileStatuses([]);
		} finally {
			setIsScanningConfigFiles(false);
		}
	}, [cacheKey, server.directory]);

	// Show the last known list at once, but rescan on every visit: a server's
	// first start writes files (bukkit.yml, spigot.yml…) that weren't there.
	React.useEffect(() => {
		const cachedStatuses = managedConfigFileStatusCache.get(cacheKey);
		if (cachedStatuses) {
			setManagedConfigFileStatuses(cachedStatuses);
		}

		void refreshManagedConfigFiles();
	}, [cacheKey, refreshManagedConfigFiles]);

	// A config file save may have staged a change for the next start.
	const handleConfigFilesChanged = React.useCallback(async () => {
		await Promise.all([refreshManagedConfigFiles(), refreshPending()]);
	}, [refreshManagedConfigFiles, refreshPending]);

	const handleManualSync = React.useCallback(async () => {
		if (isBusy || !isStoppedStatus(server.status)) return;

		setIsBusy(true);
		try {
			const synced = await syncMserveJsonWithRepair(server.directory, () => server, server.id);
			if (!synced) {
				toast.error('Sync cancelled. mserve.json rebuild was not completed.');
				return;
			}

			updateServer(server.id, mapSyncedConfigToServer(synced.config));

			toast.success(synced.message);
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to sync mserve.json.');
			toast.error(message);
		} finally {
			setIsBusy(false);
		}
	}, [isBusy, server, setIsBusy, updateServer]);

	const handleDelete = React.useCallback(async () => {
		if (isBusy) return;

		setIsBusy(true);
		try {
			await invoke('delete_server', { directory: server.directory });
			clearTerminalSession();
			removeServer(server.id, { folderDeleted: true });
			navigate('/');
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to delete server.');
			toast.error(message);
		} finally {
			setIsBusy(false);
		}
	}, [clearTerminalSession, isBusy, navigate, removeServer, server.directory, server.id, setIsBusy]);

	const handleRemoveServer = React.useCallback(async () => {
		if (isBusy || !isStoppedStatus(server.status)) return;

		setIsBusy(true);
		try {
			clearTerminalSession();
			removeServer(server.id);
			toast.success(`Removed ${server.name} from mserve.`);
			navigate('/');
		} finally {
			setIsBusy(false);
		}
	}, [
		clearTerminalSession,
		isBusy,
		navigate,
		removeServer,
		server.id,
		server.name,
		server.status,
		setIsBusy,
	]);

	const baseSections = React.useMemo(
		() => getBaseSections(providerKind, experienceLevel),
		[providerKind, experienceLevel],
	);

	const configFileSections = React.useMemo(() => {
		const statusMap = new Map(managedConfigFileStatuses.map((entry) => [entry.fileName, entry.exists]));
		return managedConfigFileDefinitions
			.filter(
				(definition) =>
					statusMap.get(definition.fileName) && isConfigFileVisibleAtLevel(definition, experienceLevel),
			)
			.map(getConfigFileSection);
	}, [managedConfigFileDefinitions, managedConfigFileStatuses, experienceLevel]);

	const isLocked = isBusy || !isStoppedStatus(server.status);
	const sectionProps: SectionProps = {
		clearTerminalSession,
		server,
		javaRuntimes,
		isBusy,
		setIsBusy,
		syncServerContents,
		isLocked,
		onRemoveServer: handleRemoveServer,
		onDeleteServer: handleDelete,
		onConfigFilesChanged: handleConfigFilesChanged,
	};

	const sections: SettingsSection[] = [...baseSections, ...configFileSections, DANGER_ZONE_SECTION].map(
		(section) => ({
			...section,
			sidebarAddon: pendingSectionIds.has(section.id) ? <PendingDot /> : undefined,
			render: () => section.render(sectionProps),
		}),
	);

	// Only show the loading row on the very first scan; later refreshes (e.g. after
	// saving a config file) keep the list visible to avoid a collapse/flicker.
	const showConfigFileLoading = isScanningConfigFiles && managedConfigFileStatuses.length === 0;
	const groups: SettingsGroup[] = [
		{ id: 'server', title: 'Server' },
		{
			id: 'config-files',
			title: 'Config files',
			loadingLabel: showConfigFileLoading ? 'Detecting config files...' : undefined,
		},
		{ id: 'danger' },
	];

	return (
		<EditServerSettingsProvider
			server={server}
			javaRuntimes={javaRuntimes}
			disabled={isBusy}
			onSaved={syncServerContents}
			onManualSync={handleManualSync}>
			<SettingsLayout
				groups={groups}
				sections={sections}
				hashAliases={LEGACY_SECTION_HASHES}
				navigationDisabled={isBusy}
				banner={
					<PendingSettingsBanner
						onRestart={onRestart && canRestartStatus(server.status) ? onRestart : undefined}
						disabled={isBusy}
					/>
				}
				renderOverlay={(section) =>
					isLocked && isSectionLockedWhileRunning(section.id as SectionId) ? (
						<LockedNotice />
					) : null
				}
			/>
		</EditServerSettingsProvider>
	);
}
