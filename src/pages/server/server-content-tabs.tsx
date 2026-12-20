import React from 'react';
import clsx from 'clsx';
import {
	Archive,
	Blocks,
	ChartColumnIncreasing,
	Globe,
	Home,
	Network,
	Package,
	Plug,
	Settings,
	ToyBrick,
} from 'lucide-react';
import { Link } from 'react-router-dom';
import { Button } from '@/components/ui/button';
import type { ServerContentTab } from './server-types';

type ServerContentTabsProps = {
	activeTab: ServerContentTab;
	serverId: string;
	availableTabs?: ServerContentTab[];
};

const tabMeta: Record<ServerContentTab, { icon: React.ReactNode; label: string }> = {
	overview: { icon: <Home />, label: 'Overview' },
	network: { icon: <Network />, label: 'Network' },
	statistics: { icon: <ChartColumnIncreasing />, label: 'Statistics' },
	toybox: { icon: <ToyBrick />, label: 'Toybox' },
	plugins: { icon: <Plug />, label: 'Plugins' },
	mods: { icon: <Blocks />, label: 'Mods' },
	worlds: { icon: <Globe />, label: 'Worlds' },
	datapacks: { icon: <Package />, label: 'Datapacks' },
	backups: { icon: <Archive />, label: 'Backups' },
	settings: { icon: <Settings />, label: 'Settings' },
};

/**
 * Every server tab in display order. This is the one place the order is defined:
 * `getAvailableServerContentTabs` filters it, so a new tab is added here once.
 */
export const SERVER_TABS: ServerContentTab[] = [
	'overview',
	'network',
	'settings',
	'statistics',
	'toybox',
	'plugins',
	'mods',
	'worlds',
	'datapacks',
	'backups',
];

export const isServerContentTab = (value: string | undefined): value is ServerContentTab =>
	value !== undefined && SERVER_TABS.includes(value as ServerContentTab);

export const getServerContentTabUrl = (serverId: string, tab: ServerContentTab) =>
	`/servers/${encodeURIComponent(serverId)}/${tab}`;

/** Tabs a server of this provider kind shows, in `SERVER_TABS` order. */
export const getAvailableServerContentTabs = (providerKind?: string | null): ServerContentTab[] => {
	const isAvailable = (tab: ServerContentTab): boolean => {
		switch (tab) {
			// Only a proxy fronts a network of backends.
			case 'network':
				return providerKind === 'proxy';
			// Modded servers load mods, not plugins; everything else (except vanilla)
			// gets the plugins tab.
			case 'mods':
				return providerKind === 'modded';
			case 'plugins':
				return providerKind !== 'modded' && providerKind !== 'vanilla';
			// A proxy has no worlds of its own, and no game to play with.
			case 'toybox':
			case 'worlds':
			case 'datapacks':
			case 'backups':
				return providerKind !== 'proxy';
			default:
				return true;
		}
	};
	return SERVER_TABS.filter(isAvailable);
};

const ServerContentTabs: React.FC<ServerContentTabsProps> = ({
	activeTab,
	serverId,
	availableTabs = SERVER_TABS,
}) => {
	return (
		<div className='flex gap-2 w-full border-b-2'>
			{availableTabs.map((item) => (
				<Button
					key={item}
					className={clsx(
						'rounded-b-none border-b-2 -mb-0.5',
						activeTab === item
							? 'bg-accent/75 border-b-accent text-accent-foreground hover:bg-accent/75 cursor-default'
							: 'border-transparent bg-transparent hover:border-border',
					)}
					variant='secondary'
					asChild>
					<Link
						aria-current={activeTab === item ? 'page' : undefined}
						to={getServerContentTabUrl(serverId, item)}>
						<span className='flex items-center justify-center gap-2'>
							{tabMeta[item].icon}
							{tabMeta[item].label}
						</span>
					</Link>
				</Button>
			))}
		</div>
	);
};

export default React.memo(ServerContentTabs);
