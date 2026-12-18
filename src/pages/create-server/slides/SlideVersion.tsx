import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { ArrowLeft, ArrowRight, Download } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Field } from '@/components/ui/field';
import { Spinner } from '@/components/ui/spinner';
import { useExperience } from '@/data/user';
import { useJavaRuntimes } from '@/data/java-runtimes';
import EmptyState from '@/components/empty-state';
import {
	downloadAndResolveJarRow,
	resolveJarRow,
	type DownloadServerJarProgressEvent,
	type JarVersionRow,
} from '@/lib/jar-download-service';
import { getProviderDisplayName, providerNeedsInstaller } from '@/lib/server-provider';
import ModrinthBrowser from '@/components/modrinth/modrinth-browser';
import { useCreateServer } from '../CreateServerContext';
import type { PathValidationResult } from '../create-server-form';
import { MODPACK_ICON } from '../provider-options';
import WizardJavaSection from '../wizard-java-section';
import JarBrowser from '@/components/jar-browser/jar-browser';
import SlideShell from './SlideShell';
import { getErrorMessage } from '@/lib/utils';
import ManualJarFields from '../manual-jar-fields';

const SlideVersion: React.FC = () => {
	const {
		form,
		updateField,
		nextSlide,
		prevSlide,
		setError,
		clearError,
		modpack,
		setModpack,
		providerChoice,
	} = useCreateServer();
	const sourceMode = providerChoice?.source ?? null;
	const chosenProvider = providerChoice?.source === 'software' ? providerChoice.provider : null;
	const [isLoadingRows, setIsLoadingRows] = React.useState(false);
	const [selectedRow, setSelectedRow] = React.useState<JarVersionRow | null>(null);
	const [isDownloading, setIsDownloading] = React.useState(false);
	const [downloadProgress, setDownloadProgress] = React.useState(0);
	// Forge has no server jar to download: its installer runs when the server is created.
	const installsOnCreate = chosenProvider !== null && providerNeedsInstaller(chosenProvider);
	const rowInstallsOnCreate = selectedRow !== null && providerNeedsInstaller(selectedRow.providerId);
	const { runtimes, isLoading: isCheckingJavaCompatibility } = useJavaRuntimes();

	const installedMajors = React.useMemo(
		() => Array.from(new Set(runtimes.map((runtime) => runtime.majorVersion))).sort((a, b) => b - a),
		[runtimes],
	);

	const { isAdvanced } = useExperience();

	// The provider + Minecraft version the Java section checks against.
	const javaTarget = React.useMemo(() => {
		if (sourceMode === 'modpack') {
			const minecraftVersion = modpack?.version.gameVersions[0];
			return modpack && minecraftVersion
				? { name: modpack.version.loaders[0] ?? 'fabric', minecraft_version: minecraftVersion }
				: null;
		}
		if (selectedRow) {
			return { name: selectedRow.providerId, minecraft_version: selectedRow.minecraftVersion };
		}
		return form.provider?.minecraft_version.trim() ? form.provider : null;
	}, [form.provider, modpack, selectedRow, sourceMode]);

	const onContinue = async () => {
		if (isDownloading || !sourceMode) return;

		if (sourceMode === 'modpack') {
			if (!modpack) {
				setError('Pick a modpack version to continue.');
				return;
			}
			clearError();
			nextSlide();
			return;
		}

		try {
			if (selectedRow && rowInstallsOnCreate) {
				// Pin the exact loader build now so the review shows what gets installed.
				setIsDownloading(true);
				try {
					const { provider } = await resolveJarRow(selectedRow);
					setModpack(null);
					updateField('file', '');
					updateField('provider', provider);
					clearError();
					nextSlide();
				} finally {
					setIsDownloading(false);
				}
				return;
			}

			if (selectedRow) {
				const downloadId =
					typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
						? crypto.randomUUID()
						: `${Date.now()}-${Math.random().toString(16).slice(2)}`;

				let unlisten: UnlistenFn | null = null;
				setDownloadProgress(0);
				setIsDownloading(true);

				try {
					unlisten = await listen<DownloadServerJarProgressEvent>(
						'server-jar-download-progress',
						(event) => {
							if (event.payload.downloadId !== downloadId) return;

							const nextProgress = Number.isFinite(event.payload.progress)
								? Math.max(0, Math.min(1, event.payload.progress))
								: 0;
							setDownloadProgress(nextProgress);
						},
					);

					const { result, provider } = await downloadAndResolveJarRow(selectedRow, { downloadId });
					const fileValidation = await invoke<PathValidationResult>('validate_path', {
						path: result.path,
					});

					if (!fileValidation.exists || !fileValidation.isFile) {
						throw new Error('Downloaded jar could not be validated. Please try again.');
					}

					setDownloadProgress(1);
					setModpack(null);
					updateField('file', result.path);
					updateField('provider', provider);
					clearError();
					nextSlide();
					return;
				} finally {
					if (unlisten) {
						unlisten();
					}
					setIsDownloading(false);
					setDownloadProgress(0);
				}
			}

			const file = form.file.trim();
			if (!file) {
				setError('Please choose a server jar file.');
				return;
			}

			if (!file.toLowerCase().endsWith('.jar')) {
				setError('Server file must be a .jar file.');
				return;
			}

			const fileValidation = await invoke<PathValidationResult>('validate_path', { path: file });
			if (!fileValidation.exists || !fileValidation.isFile) {
				setError('Please choose a valid server jar file.');
				return;
			}

			if (!form.provider) {
				setError('Provider details are required for manual jar selection.');
				return;
			}

			const provider = {
				...form.provider,
				file,
			};

			if (!provider.minecraft_version.trim() || !provider.provider_version.trim()) {
				setError('Fill provider minecraft version and provider version before continuing.');
				return;
			}

			setModpack(null);
			updateField('provider', provider);
			clearError();
			nextSlide();
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to validate jar file path.');
			setError(message);
		}
	};

	return (
		<SlideShell
			fullWidth
			title={
				sourceMode === 'modpack'
					? 'Choose a modpack'
					: chosenProvider
						? `Choose a ${getProviderDisplayName(chosenProvider)} version`
						: 'Choose a version'
			}
			helpTopic='providers'
			description={
				sourceMode === 'modpack'
					? 'Pick a Modrinth modpack and the version to install.'
					: installsOnCreate
						? 'The newest stable version is tagged Latest. mserve runs its installer for you when the server is created.'
						: 'The newest stable version is tagged Latest. mserve downloads the one you pick.'
			}
			actions={
				<Button
					type='button'
					onClick={onContinue}
					disabled={!sourceMode || isDownloading || (sourceMode === 'software' && isLoadingRows)}
					className='relative overflow-hidden'>
					{sourceMode === 'modpack' || (!selectedRow && form.file.length > 0) ? (
						<>
							Continue <ArrowRight />
						</>
					) : isDownloading ? (
						<>
							<Spinner /> {rowInstallsOnCreate ? 'Checking version...' : 'Downloading & Continuing...'}
						</>
					) : rowInstallsOnCreate ? (
						<>
							Continue <ArrowRight />
						</>
					) : (
						<>
							<Download /> Download & Continue
						</>
					)}
					{isDownloading && !rowInstallsOnCreate && (
						<span className='pointer-events-none absolute inset-x-0 bottom-0 h-1 w-full bg-accent/20'>
							<span
								className='block h-full bg-accent transition-[width] duration-150 ease-linear'
								style={{ width: `${Math.round(downloadProgress * 100)}%` }}
							/>
						</span>
					)}
				</Button>
			}>
			<div className='flex flex-col gap-4'>
				{!sourceMode && (
					<EmptyState
						title='No server type picked yet'
						description='Go back one step and pick what you want to run.'
						action={{ label: 'Back', icon: ArrowLeft, onClick: prevSlide }}
					/>
				)}

				{sourceMode === 'modpack' &&
					(modpack ? (
						<div className='rounded-md border-2 border-accent/50 bg-accent/10 px-4 py-3 text-sm flex items-center justify-between gap-4'>
							<span className='flex items-center gap-3'>
								<MODPACK_ICON className='size-5 shrink-0 text-accent' />
								<span>
									Selected modpack: <span className='font-bold'>{modpack.title}</span>{' '}
									<span className='text-muted-foreground'>
										{modpack.version.versionNumber} (Minecraft{' '}
										{modpack.version.gameVersions[0] ?? 'unknown'})
									</span>
								</span>
							</span>
							<Button type='button' variant='secondary' onClick={() => setModpack(null)}>
								Change
							</Button>
						</div>
					) : (
						<>
							<div className='h-[60vh] min-h-96'>
								<ModrinthBrowser
									projectType='modpack'
									installLabel='Use'
									onInstallVersion={async (version, project) => {
										setModpack({
											projectId: project.projectId,
											slug: project.slug,
											title: project.title,
											pageUrl: project.pageUrl,
											version,
										});
										clearError();
									}}
								/>
							</div>
							<p className='text-xs text-muted-foreground'>
								The pack&apos;s files, configs, and mod loader (Fabric, Forge, or NeoForge) are
								installed automatically when the server is created.
							</p>
						</>
					))}

				{sourceMode === 'software' && chosenProvider && (
					<Field>
						<JarBrowser
							provider={chosenProvider}
							selectedRowId={selectedRow?.id ?? null}
							onSelectRow={setSelectedRow}
							onLoadingChange={setIsLoadingRows}
							onLoadError={setError}
							disabled={isDownloading}
							installedMajors={installedMajors}
							isCheckingJavaCompatibility={isCheckingJavaCompatibility}
						/>
					</Field>
				)}

				{sourceMode === 'software' && isAdvanced && <ManualJarFields />}

				{sourceMode && (sourceMode === 'software' || modpack) && (
					<WizardJavaSection
						target={javaTarget}
						value={form.java_installation}
						onChange={(next) => updateField('java_installation', next)}
						disabled={isDownloading}
					/>
				)}
			</div>
		</SlideShell>
	);
};

export default SlideVersion;
