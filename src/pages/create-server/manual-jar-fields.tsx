import * as React from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { FolderOpen } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Checkbox } from '@/components/ui/checkbox';
import { Field } from '@/components/ui/field';
import { Input } from '@/components/ui/input';
import { Label } from '@/components/ui/label';
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@/components/ui/select';
import { parseJdkVersions } from '@/lib/java-compatibility';
import { inferProviderFromJarPath, inferVersionFromJarPath } from '@/lib/server-provider-capabilities';
import {
	createProvider,
	getProviderDisplayName,
	isServerProvider,
	PROVIDER_NAMES,
} from '@/lib/server-provider';
import { useCreateServer } from './CreateServerContext';
import { examplePaths } from '@/lib/platform';
import { getErrorMessage } from '@/lib/utils';

/** The Advanced experience level's fields for picking a jar by hand and describing its provider. */
const ManualJarFields: React.FC = () => {
	const { form, updateField, setError, clearError } = useCreateServer();
	const inferredProvider = React.useMemo(() => inferProviderFromJarPath(form.file), [form.file]);
	const inferredVersion = React.useMemo(() => inferVersionFromJarPath(form.file), [form.file]);

	const applyInferredMetadata = React.useCallback(
		(filePath: string) => {
			const providerName = inferProviderFromJarPath(filePath);
			const version = inferVersionFromJarPath(filePath);

			if (!providerName && !form.provider) {
				return;
			}

			const base = providerName
				? createProvider(providerName)
				: (form.provider ?? createProvider('vanilla'));

			const nextProvider = {
				...base,
				file: filePath,
				minecraft_version: version ?? base.minecraft_version,
				provider_version: version ?? base.provider_version,
			};

			updateField('provider', nextProvider);
		},
		[form.provider, updateField],
	);

	const onPickServerFile = async () => {
		try {
			const selected = await openDialog({
				directory: false,
				multiple: false,
				filters: [
					{
						extensions: ['jar'],
						name: 'Jar Files',
					},
				],
				title: 'Choose server jar file',
			});

			if (typeof selected === 'string') {
				updateField('file', selected);
				applyInferredMetadata(selected);
				clearError();
			}
		} catch (err) {
			const message = getErrorMessage(err, 'Could not open file picker.');
			setError(message);
		}
	};

	return (
		<>
			<Field>
				<Label htmlFor='create-server-file'>Jar file location</Label>
				<div className='flex gap-2'>
					<Input
						id='create-server-file'
						placeholder={examplePaths.serverJar}
						value={form.file}
						onChange={(event) => {
							const nextFile = event.target.value;
							updateField('file', nextFile);
							applyInferredMetadata(nextFile);
						}}
					/>
					<Button type='button' variant='secondary' onClick={onPickServerFile}>
						<FolderOpen /> Browse
					</Button>
				</div>
			</Field>

			<Field>
				<Label htmlFor='create-server-provider'>Server provider</Label>
				<Select
					value={form.provider?.name ?? ''}
					onValueChange={(value) => {
						if (!isServerProvider(value)) return;
						const base = createProvider(value);
						const existing = form.provider;
						updateField('provider', {
							...base,
							file: form.file || existing?.file || base.file,
							minecraft_version: existing?.minecraft_version || base.minecraft_version,
							provider_version: existing?.provider_version || base.provider_version,
							jdk_versions: existing?.jdk_versions.length
								? existing.jdk_versions
								: base.jdk_versions,
							supported_telemetry: existing?.supported_telemetry.length
								? existing.supported_telemetry
								: base.supported_telemetry,
							stable: existing?.stable ?? base.stable,
							download_url: existing?.download_url ?? base.download_url,
						});
					}}>
					<SelectTrigger id='create-server-provider' className='w-full'>
						<SelectValue placeholder='Select provider' />
					</SelectTrigger>
					<SelectContent>
						{PROVIDER_NAMES.map((option) => (
							<SelectItem key={option} value={option}>
								{getProviderDisplayName(option)}
							</SelectItem>
						))}
					</SelectContent>
				</Select>
				<p className='text-xs text-muted-foreground'>
					{inferredProvider
						? `Detected from filename: ${getProviderDisplayName(inferredProvider)}`
						: 'Provider could not be detected automatically from this filename.'}
				</p>
			</Field>

			<Field>
				<Label htmlFor='create-server-mc-version'>Minecraft version</Label>
				<Input
					id='create-server-mc-version'
					placeholder='1.21.11'
					value={form.provider?.minecraft_version ?? inferredVersion ?? ''}
					onChange={(event) => {
						if (!form.provider) return;
						updateField('provider', {
							...form.provider,
							minecraft_version: event.target.value,
						});
					}}
				/>
			</Field>

			<Field>
				<Label htmlFor='create-server-provider-version'>Provider version</Label>
				<Input
					id='create-server-provider-version'
					placeholder='130'
					value={form.provider?.provider_version ?? inferredVersion ?? ''}
					onChange={(event) => {
						if (!form.provider) return;
						updateField('provider', {
							...form.provider,
							provider_version: event.target.value,
						});
					}}
				/>
			</Field>

			<Field>
				<Label htmlFor='create-server-provider-jdks'>
					Supported JDK versions (comma separated)
				</Label>
				<Input
					id='create-server-provider-jdks'
					placeholder='17, 21'
					value={(form.provider?.jdk_versions ?? [21]).join(', ')}
					onChange={(event) => {
						if (!form.provider) return;
						updateField('provider', {
							...form.provider,
							jdk_versions: parseJdkVersions(event.target.value),
						});
					}}
				/>
			</Field>

			<Field>
				<Label className='flex items-center gap-3'>
					<Checkbox
						checked={form.provider?.stable ?? true}
						onCheckedChange={(checked) => {
							if (!form.provider) return;
							updateField('provider', {
								...form.provider,
								stable: typeof checked === 'boolean' ? checked : false,
							});
						}}
					/>
					Stable provider build
				</Label>
			</Field>
			<p className='text-sm text-amber-600'>
				You are using the Advanced experience level. Manual jar flow requires complete provider metadata.
			</p>
		</>
	);
};

export default ManualJarFields;
