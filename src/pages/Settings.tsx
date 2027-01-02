import React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { isStoppedStatus, useServers } from '../data/servers';
import { useNetworks } from '../data/networks';
import { useUser } from '../data/user';
import { useTheme } from '@/components/theme-provider';
import { HelpButton } from '@/components/help/help-button';
import { LegalDocument } from '@/components/legal-document';
import { ThirdPartyLicenses } from '@/components/third-party-licenses';
import { type SettingsGroup, type SettingsSection, SettingsLayout } from '@/components/settings/settings-layout';
import { PRIVACY_POLICY, TERMS_OF_SERVICE } from '@/lib/legal-documents';
import { clearAppStorage } from '@/lib/local-storage';
import { getErrorMessage } from '@/lib/utils';
import { toast } from 'sonner';
import SettingsAppearanceSection from './settings/settings-appearance-section';
import SettingsBehaviorSection from './settings/settings-behavior-section';
import SettingsTunnelSection from './settings/settings-tunnel-section';
import SettingsJavaSection from './settings/settings-java-section';
import SettingsServerPageSection from './settings/settings-server-page-section';
import SettingsDataSection from './settings/settings-data-section';
import SettingsUpdateSection from './settings/settings-update-section';
import { useAppUpdate } from './settings/hooks/use-app-update';

const SETTINGS_GROUPS: SettingsGroup[] = [
	{ id: 'app', title: 'App' },
	{ id: 'servers', title: 'Servers' },
	{ id: 'data', title: 'Data' },
	{ id: 'legal', title: 'Legal' },
];

/** What "Clear all data" removes outside the webview. Both are safe to run again. */
const BACKEND_DATA = [
	{ command: 'disconnect_playit_account', label: 'the playit.gg account key' },
	{ command: 'clear_server_statistics', label: 'server statistics' },
];

const Settings: React.FC = () => {
	const { servers, resetServers } = useServers();
	const { networks, removeNetwork } = useNetworks();
	const { resetUser } = useUser();
	const { setTheme } = useTheme();
	const {
		currentVersion,
		isVersionReady,
		isCheckingUpdate,
		isInstallingUpdate,
		availableUpdate,
		updateMessage,
		errorMessage,
		checkForUpdates,
		installUpdate,
	} = useAppUpdate();

	// A running server would keep running with no way left to stop it.
	const hasRunningServers = servers.some((server) => !isStoppedStatus(server.status));
	// Installing an update closes mserve, which takes live server processes with it.
	const liveServerNames = servers
		.filter((server) => !isStoppedStatus(server.status) && server.status !== 'sleeping')
		.map((server) => server.name);

	const handleClearAllData = async () => {
		if (hasRunningServers) {
			toast.error('Stop every server before clearing all data.');
			return;
		}
		// Everything here runs before the first await, so no server can start in between and then be
		// dropped from the list while running.
		// Storage first: the resets below then persist their defaults.
		clearAppStorage();
		resetServers();
		for (const network of networks) removeNetwork(network.id);
		resetUser();
		setTheme('dark');

		const results = await Promise.allSettled(BACKEND_DATA.map(({ command }) => invoke(command)));
		const failures = results.flatMap((result, index) =>
			result.status === 'rejected'
				? [`${BACKEND_DATA[index].label} (${getErrorMessage(result.reason, 'unknown error')})`]
				: [],
		);
		if (failures.length > 0) {
			toast.error('Some data was not cleared', {
				description: `Not cleared: ${failures.join(' and ')}. Everything else was cleared. Use Clear all data again to retry.`,
				duration: Infinity,
			});
			return;
		}
		toast.success('All data has been cleared!');
	};

	const sections: SettingsSection[] = [
		{
			id: 'appearance',
			group: 'app',
			title: 'Appearance',
			description: 'Customize how the app looks.',
			keywords: ['theme', 'dark', 'light', 'mode', 'color', 'dashboard', 'background', 'veil'],
			render: () => <SettingsAppearanceSection />,
		},
		{
			id: 'behavior',
			group: 'app',
			title: 'Behavior & experience',
			description: 'Your experience level and how the app behaves in certain situations.',
			keywords: [
				'experience',
				'level',
				'beginner',
				'standard',
				'advanced',
				'close',
				'quit',
				'warning',
				'update checks',
				'startup',
				'welcome',
				'tour',
				'onboarding',
			],
			render: () => <SettingsBehaviorSection />,
		},
		{
			id: 'updates',
			group: 'app',
			title: 'Updates',
			description: 'Check for and install over-the-air updates of mserve.',
			keywords: ['update', 'version', 'upgrade', 'install', 'release', 'changelog', 'new'],
			render: () => (
				<SettingsUpdateSection
					currentVersion={currentVersion}
					isVersionReady={isVersionReady}
					updateMessage={updateMessage}
					errorMessage={errorMessage}
					isCheckingUpdate={isCheckingUpdate}
					isInstallingUpdate={isInstallingUpdate}
					availableUpdateVersion={availableUpdate?.version ?? null}
					availableUpdateNotes={availableUpdate?.body ?? null}
					onCheckForUpdates={checkForUpdates}
					onInstallUpdate={installUpdate}
					liveServerNames={liveServerNames}
				/>
			),
		},
		{
			id: 'server-page',
			group: 'servers',
			title: 'Server page display',
			description: "What a server's overview shows besides its status, controls, and address.",
			keywords: [
				'overview',
				'stats',
				'metrics',
				'live',
				'details',
				'cpu',
				'ram',
				'players',
				'tps',
				'uptime',
				'display',
			],
			render: () => <SettingsServerPageSection />,
		},
		{
			id: 'java',
			group: 'servers',
			title: 'Java defaults',
			titleAddon: <HelpButton topic='java' />,
			description:
				'Choose the Java used when a server is set to Automatic. Leave on Automatic to let each server pick the version that matches its Minecraft version.',
			keywords: ['java', 'jdk', 'runtime', 'default', 'installation', 'path', 'rescan'],
			render: () => <SettingsJavaSection />,
		},
		{
			id: 'tunnel',
			group: 'servers',
			title: 'Tunnel',
			titleAddon: <HelpButton topic='tunneling' />,
			description:
				'Connect a free playit.gg account to make your servers reachable over the internet without port forwarding.',
			keywords: ['tunnel', 'playit', 'account', 'connect', 'disconnect', 'public', 'internet', 'port forward'],
			render: () => <SettingsTunnelSection />,
		},
		{
			id: 'data',
			group: 'data',
			title: 'Data & storage',
			description: 'Where your servers live, where exports go, and the data mserve stores and sends.',
			keywords: ['data', 'storage', 'privacy', 'root', 'path', 'folder', 'directory', 'export', 'downloads', 'clear', 'reset', 'statistics', 'playit', 'error', 'crash', 'report', 'sentry', 'public ip', 'address', 'ipify'],
			render: () => (
				<SettingsDataSection onClearAllData={handleClearAllData} canClearAllData={!hasRunningServers} />
			),
		},
		{
			id: 'privacy',
			group: 'legal',
			title: 'Privacy Policy',
			description: 'What mserve stores on your computer, what it sends and how to stop it.',
			keywords: ['legal', 'gdpr', 'personal data', 'sentry', 'error reports', 'ip address', 'services'],
			render: () => <LegalDocument markdown={PRIVACY_POLICY} />,
		},
		{
			id: 'terms',
			group: 'legal',
			title: 'Terms of Service',
			description: 'The rules for using mserve, and what you and the developer are responsible for.',
			keywords: ['legal', 'tos', 'license', 'eula', 'mojang', 'minecraft', 'warranty', 'liability'],
			render: () => <LegalDocument markdown={TERMS_OF_SERVICE} />,
		},
		{
			id: 'licenses',
			group: 'legal',
			title: 'Third-party licenses',
			description: 'The libraries, fonts and other work by others that mserve is built with. Thank you to everyone who made them.',
			keywords: ['legal', 'open source', 'license', 'libraries', 'credits', 'attribution', 'notices', 'copyright'],
			render: () => <ThirdPartyLicenses />,
		},
	];

	return (
		<main className='h-full w-full px-12 pt-18'>
			<SettingsLayout groups={SETTINGS_GROUPS} sections={sections} />
		</main>
	);
};

export default Settings;
