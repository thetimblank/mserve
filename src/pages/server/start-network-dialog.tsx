import React from 'react';
import { isStoppedStatus, type Server, useServers } from '@/data/servers';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import { toast } from 'sonner';
import { useServerJavaResolver } from '@/data/java-download';
import { startServer } from '@/lib/server-controls';
import type { ManagedNetwork } from '@/lib/network-schema';

type StartNetworkDialogProps = {
	open: boolean;
	onOpenChange: (open: boolean) => void;
	server: Server;
	network: ManagedNetwork;
	onStart: () => Promise<void>;
};

/** Asks whether to start a networked server alone or along with its network. */
export const StartNetworkDialog: React.FC<StartNetworkDialogProps> = ({
	open,
	onOpenChange,
	server,
	network,
	onStart,
}) => {
	const { servers, setServerStatus, updateServerStats } = useServers();
	const resolveServerJava = useServerJavaResolver();

	const handleStartWithNetwork = React.useCallback(async () => {
		const isProxy = network.proxyServerId === server.id;

		const otherServerIds = isProxy
			? network.members.map((m) => m.serverId)
			: network.proxyServerId
				? [network.proxyServerId]
				: [];

		const otherServers = servers.filter(
			(s) => otherServerIds.includes(s.id) && isStoppedStatus(s.status),
		);

		// The shared start path: resolves (or offers to download) Java, sets the
		// optimistic status and toasts its own errors.
		for (const other of otherServers) {
			const javaExecutable = await resolveServerJava(other);
			if (!javaExecutable) continue;
			if (await startServer({ server: other, javaExecutable, setServerStatus, updateServerStats })) {
				toast.info(`Starting ${other.name}…`);
			}
		}

		void onStart();
	}, [server, network, servers, resolveServerJava, setServerStatus, updateServerStats, onStart]);

	return (
		<AlertDialog open={open} onOpenChange={onOpenChange}>
			<AlertDialogContent>
				<AlertDialogHeader>
					<AlertDialogTitle>How do you want to start?</AlertDialogTitle>
					<AlertDialogDescription>
						{server.name} is part of the network{' '}
						<span className='font-semibold'>{network.name}</span>.{' '}
						{network.proxyServerId === server.id
							? 'Starting with network will also start all offline member servers.'
							: 'Starting with network will also start the proxy server if it is offline.'}
					</AlertDialogDescription>
				</AlertDialogHeader>
				<AlertDialogFooter>
					<AlertDialogCancel>Cancel</AlertDialogCancel>
					<AlertDialogAction
						onClick={() => {
							onOpenChange(false);
							void onStart();
						}}
						className='bg-secondary text-secondary-foreground hover:bg-secondary/80'
					>
						Start Alone
					</AlertDialogAction>
					<AlertDialogAction
						onClick={() => {
							onOpenChange(false);
							void handleStartWithNetwork();
						}}
					>
						Start with Network
					</AlertDialogAction>
				</AlertDialogFooter>
			</AlertDialogContent>
		</AlertDialog>
	);
};
