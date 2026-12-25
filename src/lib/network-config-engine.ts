/**
 * The entry points the (hidden) Server Networks page uses: review the changes a
 * network needs, then write them. The work is in `network/plan.ts`, which the
 * proxy's Network tab uses too.
 */
import type { Server } from '@/data/servers';
import type { ManagedNetwork } from '@/lib/network-schema';
import { planNetwork, writeNetworkChanges, type NetworkFileChange } from '@/lib/network/plan';

export { readNetworksConfig, writeNetworksConfig } from './network-config-files';
export {
	diagnoseNetwork,
	getNetworkConfigDiagnostics,
	getNetworkRuntimeBlockers,
	isVelocityProxy,
	type NetworkDiagnostic,
	networkHasBlockingErrors,
} from './network-diagnostics';

export type { NetworkFileChange };

export interface NetworkApplyPlan {
	changes: NetworkFileChange[];
}

/** Every config-file edit needed to realize `network` on disk. Throws if there is no usable proxy. */
export const planNetworkApply = async (network: ManagedNetwork, servers: Server[]): Promise<NetworkApplyPlan> => {
	if (!servers.some((server) => server.id === network.proxyServerId)) {
		throw new Error('Assign a proxy server to this network before applying.');
	}
	const plan = await planNetwork(network, [network], servers);
	if (plan.problems.length > 0) {
		throw new Error(plan.problems.map((problem) => `${problem.serverName}: ${problem.message}`).join(' '));
	}
	return { changes: plan.changes };
};

/** Write every change to disk. */
export const applyNetworkPlan = async (plan: NetworkApplyPlan): Promise<void> => {
	const failed = (await writeNetworkChanges(plan.changes)).filter((result) => result.error);
	if (failed.length > 0) {
		throw new Error(failed.map((result) => `${result.change.serverName}: ${result.error}`).join(' '));
	}
};
