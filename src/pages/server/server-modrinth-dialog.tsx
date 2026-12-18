import React from 'react';
import { isStoppedStatus, type Server } from '@/data/servers';
import { toast } from 'sonner';
import ModrinthBrowserDialog from '@/components/modrinth/modrinth-browser-dialog';
import {
	installModrinthFile,
	resolveModrinthGameVersion,
	resolveModrinthModLoaders,
	resolveModrinthPluginLoaders,
	type ModrinthVersion,
} from '@/lib/modrinth-service';
import type { ModrinthInstallTarget } from '@/components/modrinth/modrinth-project-detail';
import { getErrorMessage } from '@/lib/utils';

export type ModrinthContentType = 'plugin' | 'mod' | 'datapack';

type ServerModrinthDialogProps = {
	/** The content being browsed; `null` keeps the dialog closed. */
	type: ModrinthContentType | null;
	onClose: () => void;
	server: Server;
	installDisabled: boolean;
	onInstalled: () => Promise<void>;
};

/** In-app Modrinth browser for plugins, mods and datapacks. */
export const ServerModrinthDialog: React.FC<ServerModrinthDialogProps> = ({
	type,
	onClose,
	server,
	installDisabled,
	onInstalled,
}) => {
	const handleModrinthInstall = React.useCallback(
		async (version: ModrinthVersion, project: ModrinthInstallTarget) => {
			if (!type) return;
			try {
				await installModrinthFile({
					directory: server.directory,
					itemType: type,
					version,
					projectTitle: project.title,
					pageUrl: project.pageUrl,
				});
				toast.success(`Installed ${project.title} ${version.versionNumber}.`);
				await onInstalled();
			} catch (err) {
				const message = getErrorMessage(err, `Failed to install ${project.title}.`);
				toast.error(message);
			}
		},
		[onInstalled, server, type],
	);

	return (
		<ModrinthBrowserDialog
			open={type !== null}
			onOpenChange={(open) => {
				if (!open) onClose();
			}}
			title={
				type === 'datapack'
					? 'Browse Datapacks on Modrinth'
					: type === 'mod'
						? 'Browse Mods on Modrinth'
						: 'Browse Plugins on Modrinth'
			}
			description={`Search, filter, and install straight into ${server.name}.`}
			projectType={type ?? 'plugin'}
			pinnedLoaders={
				type === 'plugin'
					? resolveModrinthPluginLoaders(server.provider)
					: type === 'mod'
						? resolveModrinthModLoaders(server.provider)
						: []
			}
			pinnedGameVersion={resolveModrinthGameVersion(server.provider)}
			installedFiles={(type === 'datapack'
				? server.datapacks
				: type === 'mod'
					? server.mods
					: server.plugins
			).map((item) => item.file)}
			installDisabled={installDisabled}
			installDisabledReason={
				isStoppedStatus(server.status) ? undefined : 'Stop the server before installing content.'
			}
			onInstallVersion={handleModrinthInstall}
		/>
	);
};
