/** The proxy's own values: the public port and, for experts, the forwarding secret. */
import React from 'react';
import { Eye, EyeOff, RefreshCw, Trash } from 'lucide-react';
import { toast } from 'sonner';

import { PendingBadge } from '@/components/pending-settings/pending-badge';
import { SettingsRow, SettingsRows } from '@/components/settings/settings-row';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import type { Server } from '@/data/servers';
import { useExperience } from '@/data/user';
import { useAutoSave } from '@/hooks/use-auto-save';
import { generateForwardingSecret, type ManagedNetwork } from '@/lib/network-schema';
import { getPublicPortProblem } from '@/lib/network/membership';
import type { ProxyKind } from '@/lib/network/proxy-config';
import { getErrorMessage } from '@/lib/utils';

/**
 * A typed value that saves when its field loses focus or on Enter, never half
 * typed. It follows the saved value until the user edits it.
 */
const useDraftField = (saved: string, save: (value: string) => Promise<void>) => {
	const [draft, setDraft] = React.useState<string | null>(null);
	const value = draft ?? saved;
	const autoSave = useAutoSave({
		changeKey: value,
		isDirty: draft !== null && draft !== saved,
		delayMs: null,
		save: async () => {
			try {
				await save(value);
				setDraft((current) => (current === value ? null : current));
			} catch (error) {
				toast.error(getErrorMessage(error, 'Could not save.'));
				throw error;
			}
		},
	});
	return {
		value,
		props: {
			value,
			onChange: (event: React.ChangeEvent<HTMLInputElement>) => setDraft(event.target.value),
			onBlur: autoSave.flush,
			onKeyDown: (event: React.KeyboardEvent<HTMLInputElement>) => {
				if (event.key === 'Enter') event.currentTarget.blur();
			},
		},
		isEdited: draft !== null && draft !== saved,
		set: setDraft,
		flush: autoSave.flush,
	};
};

type Props = {
	network: ManagedNetwork;
	servers: Server[];
	proxyKind: ProxyKind;
	pending: boolean;
	onPortChange: (port: number) => Promise<void>;
	onSecretChange: (secret: string) => Promise<void>;
	onDelete: () => void;
};

export const ProxySettings: React.FC<Props> = ({
	network,
	servers,
	proxyKind,
	pending,
	onPortChange,
	onSecretChange,
	onDelete,
}) => {
	const { isAdvanced } = useExperience();
	const [showSecret, setShowSecret] = React.useState(false);

	const port = useDraftField(String(network.basePort), async (value) => {
		const problem = getPublicPortProblem(value, network, servers);
		if (problem) throw new Error(problem);
		await onPortChange(Number(value));
	});
	const portProblem = port.isEdited ? getPublicPortProblem(port.value, network, servers) : null;

	const secret = useDraftField(network.forwarding.secret, async (value) => {
		if (!value.trim()) throw new Error('The forwarding secret cannot be empty.');
		await onSecretChange(value.trim());
	});

	return (
		<section className='flex flex-col gap-2'>
			<div className='flex items-center gap-2'>
				<h3 className='text-lg font-bold'>Proxy settings</h3>
				<PendingBadge show={pending} />
			</div>
			<SettingsRows>
				<SettingsRow
					title='Public port'
					htmlFor='network-public-port'
					description={portProblem ?? 'The port players connect to.'}
					control={
						<Input
							id='network-public-port'
							inputMode='numeric'
							className='w-28 font-mono'
							aria-invalid={portProblem !== null}
							{...port.props}
						/>
					}
				/>
				{proxyKind === 'velocity' && isAdvanced && (
					<SettingsRow
						title='Forwarding secret'
						htmlFor='network-secret'
						description='Proves to the backends that a player came through this proxy. mserve keeps them in step.'>
						<div className='flex items-center gap-2'>
							<Input
								id='network-secret'
								type={showSecret ? 'text' : 'password'}
								autoComplete='off'
								className='font-mono'
								{...secret.props}
							/>
							<Button
								variant='secondary'
								size='icon'
								aria-label={showSecret ? 'Hide the secret' : 'Show the secret'}
								onClick={() => setShowSecret((value) => !value)}>
								{showSecret ? <EyeOff /> : <Eye />}
							</Button>
							<Button
								variant='secondary'
								onClick={() => {
									secret.set(generateForwardingSecret());
									secret.flush();
								}}>
								<RefreshCw /> New
							</Button>
						</div>
					</SettingsRow>
				)}
				<SettingsRow
					title='Delete this network'
					description='Takes every server out and puts its settings back. No server is deleted.'
					control={
						<Button variant='destructive-secondary' onClick={onDelete}>
							<Trash /> Delete network
						</Button>
					}
				/>
			</SettingsRows>
		</section>
	);
};
