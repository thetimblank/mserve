import React from 'react';

import { HelpButton } from '@/components/help/help-button';
import type { Server } from '@/data/servers';
import { usePlayitAccount } from '@/hooks/use-playit-account';

import { useServerTunnel } from './hooks/use-server-tunnel';
import { TunnelSettingsSection } from './tunnel-settings-section';
import { TunnelSetupPrompt } from './tunnel-setup-prompt';
import { UpnpSettingsSection } from './upnp-settings-section';

const NetworkSubsection: React.FC<{
	title: string;
	description: string;
	titleAddon?: React.ReactNode;
	children: React.ReactNode;
}> = ({ title, description, titleAddon, children }) => (
	<section className='space-y-4'>
		<div className='space-y-1'>
			<div className='flex flex-wrap items-center gap-2'>
				<h3 className='text-lg leading-snug font-semibold'>{title}</h3>
				{titleAddon}
			</div>
			<p className='text-sm text-muted-foreground'>{description}</p>
		</div>
		{children}
	</section>
);

/**
 * How players reach this server from outside: a playit.gg tunnel and router
 * forwarding (UPnP), as two subsections. The "finish tunnel setup" prompt sits on
 * top, since it is the first thing to do when the wizard picked a tunnel.
 */
export const NetworkSettingsSection: React.FC<{ server: Server }> = ({ server }) => {
	const account = usePlayitAccount();
	const tunnel = useServerTunnel(server.directory);

	return (
		<div className='space-y-8'>
			<TunnelSetupPrompt tunnel={tunnel} account={account} />

			<NetworkSubsection
				title='Tunnel'
				titleAddon={<HelpButton topic='tunneling' />}
				description='Make this server reachable from anywhere over the internet (no port forwarding) using a free, persistent playit.gg address.'>
				<TunnelSettingsSection server={server} account={account} tunnel={tunnel} />
			</NetworkSubsection>

			<div role='separator' className='h-0.5 bg-border' />

			<NetworkSubsection
				title='Router forwarding'
				description="Have mserve forward this server's port on your router (UPnP) while it runs.">
				<UpnpSettingsSection server={server} />
			</NetworkSubsection>
		</div>
	);
};
