import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { toast } from 'sonner';
import { useJavaRuntimes } from '@/data/java-runtimes';
import type { Server } from '@/data/servers';
import { useUser } from '@/data/user';
import { installLoaderServer } from '@/lib/jar-download-service';
import { resolveServerJavaExecutable } from '@/lib/java-resolution';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import { installModrinthModpack, type ModpackInstallProgressEvent } from '@/lib/modrinth-service';
import { type InitServerPayload, type InitServerResult, type ServerSetupFormData } from '@/lib/mserve-sync';
import { clampRamGb } from '@/lib/ram-utils';
import { createProvider, getProviderDisplayName, isProxyProvider } from '@/lib/server-provider';
import {
	CREATE_SERVER_SLIDE_INDEX,
	createServerNeedsEula,
	createServerRunsInstaller,
} from './create-server-flow';
import { getErrorMessage } from '@/lib/utils';
import type { HostingChoice } from '@/lib/hosting-choice';
import { applyHostingChoice } from './apply-hosting-choice';
import { DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES, DEFAULT_STORAGE_LIMIT_GB } from '@/lib/mserve-consts';
import {
	joinPath,
	type ModpackSelection,
	type PathValidationResult,
	validateServerName,
} from './create-server-form';

const DONE_SLIDE_INDEX = CREATE_SERVER_SLIDE_INDEX.done;

type Args = {
	form: ServerSetupFormData;
	serverName: string;
	servers: Server[];
	serversRootPath: string;
	isResolvingServersRootPath: boolean;
	modpack: ModpackSelection | null;
	hostingChoice: HostingChoice | null;
	upnpAutoForward: boolean;
	addServer: (server: Server) => string;
	setError: (message: string | null) => void;
	setSlide: (slide: number) => void;
	setIsSubmitting: (isSubmitting: boolean) => void;
	setModpackInstallProgress: (progress: ModpackInstallProgressEvent | null) => void;
	setCreatedServerId: (serverId: string | null) => void;
};

/**
 * Checks the wizard's answers, then creates the server: from a modpack, through
 * a loader's installer, or around the picked jar.
 */
export const useRunCreateServer = ({
	form,
	serverName,
	servers,
	serversRootPath,
	isResolvingServersRootPath,
	modpack,
	hostingChoice,
	upnpAutoForward,
	addServer,
	setError,
	setSlide,
	setIsSubmitting,
	setModpackInstallProgress,
	setCreatedServerId,
}: Args) => {
	const { user } = useUser();
	const { waitForRuntimes } = useJavaRuntimes();

	return React.useCallback(async () => {
		setError(null);

		if (createServerNeedsEula(form.provider) && !form.auto_agree_eula) {
			setError("Accept Mojang's Server EULA to create the server.");
			setSlide(CREATE_SERVER_SLIDE_INDEX.review);
			return;
		}

		if (isResolvingServersRootPath) {
			setError('Still finding your servers root path. Try again in a moment.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		if (!serversRootPath.trim()) {
			setError('Set a servers root path in Settings > Data & storage first.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		const trimmedName = serverName.trim();
		const nameError = validateServerName(trimmedName, servers);
		if (nameError) {
			setError(nameError);
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		const directory = joinPath(serversRootPath, trimmedName);
		if (!directory) {
			setError('Could not resolve the target server path. Please review your settings.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		let directoryValidation: PathValidationResult;
		try {
			directoryValidation = await invoke<PathValidationResult>('validate_path', { path: directory });
		} catch (err) {
			setError(getErrorMessage(err, 'Could not check the server folder.'));
			return;
		}
		if (directoryValidation.exists && !directoryValidation.isDirectory) {
			setError('Target path is not a directory. Please change the server name.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		if (directoryValidation.exists) {
			setError('A folder with this name already exists. Please change the server name.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
			return;
		}

		// Modpack path: the backend installer populates the directory (pack files,
		// overrides, mod loader), then initialize_server adopts it.
		if (modpack) {
			setIsSubmitting(true);
			setModpackInstallProgress(null);
			let unlisten: UnlistenFn | null = null;
			try {
				const installId =
					typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
						? crypto.randomUUID()
						: `${Date.now()}-${Math.random().toString(16).slice(2)}`;

				unlisten = await listen<ModpackInstallProgressEvent>('modpack-install-progress', (event) => {
					if (event.payload.installId !== installId) return;
					setModpackInstallProgress(event.payload);
				});

				// Forge/NeoForge installers need a Java runtime; hand over the one picked
				// on the version slide, else the newest detected (the backend errors
				// clearly when it's required but missing).
				const installPromise = (async () =>
					installModrinthModpack({
						directory,
						version: modpack.version,
						javaExecutable:
							form.java_installation.trim() || ((await waitForRuntimes())[0]?.executablePath ?? null),
						installId,
					}))();

				const installed = await toast
					.promise(installPromise, {
						loading: `Installing ${modpack.title}…`,
						success: () => `Server "${trimmedName}" has been created from ${modpack.title}`,
						error: (err) => getErrorMessage(err, 'Failed to install the modpack.'),
					})
					.unwrap();
				const provider = createProvider(installed.providerName, {
					file: installed.file,
					provider_version: installed.loaderVersion,
					minecraft_version: installed.minecraftVersion,
					download_url: modpack.version.fileUrl,
					stable: modpack.version.versionType === 'release',
					...(installed.jdkVersions.length > 0 ? { jdk_versions: installed.jdkVersions } : {}),
				});

				const payload: InitServerPayload = {
					directory,
					create_directory_if_missing: true,
					adopt_existing_directory: true,
					file: installed.file,
					ram: clampRamGb(form.ram),
					ram_mode: form.ram_mode,
					storage_limit: Math.max(1, Number(form.storage_limit) || DEFAULT_STORAGE_LIMIT_GB),
					auto_restart: form.auto_restart,
					auto_backup: form.auto_backup,
					auto_backup_interval: Math.max(1, Number(form.auto_backup_interval) || DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES),
					auto_agree_eula: form.auto_agree_eula,
					java_installation: form.java_installation,
					custom_flags: ['--nogui'],
					provider,
					...(hostingChoice ? { hosting_choice: hostingChoice } : {}),
				};

				const res = await invoke<InitServerResult>('initialize_server', { payload });
				if (!res.ok) {
					throw new Error(res.message || 'Failed to initialize server.');
				}

				const serverId = addServer(
					buildCreatedServer(
						{
							...form,
							file: installed.file,
							provider,
							directory,
							create_directory_if_missing: true,
						},
						res,
					),
				);
				// The server exists now: a failure here is a toast, never a failed create.
				await applyHostingChoice({ directory, choice: hostingChoice, upnpAutoForward });
				setCreatedServerId(serverId);
				setSlide(DONE_SLIDE_INDEX);
			} catch (err) {
				const message = getErrorMessage(err, 'Failed to install the modpack.');
				setError(message);
			} finally {
				unlisten?.();
				setIsSubmitting(false);
				setModpackInstallProgress(null);
			}
			return;
		}

		// Installer path (Forge): the backend runs the loader's installer into the
		// new directory, then initialize_server adopts it, like a modpack.
		if (form.provider && createServerRunsInstaller(form.provider, form.file)) {
			const picked = form.provider;
			const displayName = getProviderDisplayName(picked.name);

			setIsSubmitting(true);
			try {
				const createPromise = (async () => {
					// The installer runs on the Java the server will start with.
					const java = resolveServerJavaExecutable({
						provider: picked,
						javaInstallation: form.java_installation,
						globalDefault: user.java_installation_default,
						runtimes: await waitForRuntimes(),
					});
					const installed = await installLoaderServer({
						directory,
						provider: picked,
						javaExecutable: java.status === 'resolved' ? java.executablePath : null,
					});
					const provider = createProvider(installed.providerName, {
						...picked,
						file: installed.file,
						provider_version: installed.loaderVersion,
						minecraft_version: installed.minecraftVersion,
						...(installed.jdkVersions.length > 0 ? { jdk_versions: installed.jdkVersions } : {}),
					});

					const payload: InitServerPayload = {
						directory,
						create_directory_if_missing: true,
						adopt_existing_directory: true,
						file: installed.file,
						ram: clampRamGb(form.ram),
						ram_mode: form.ram_mode,
						storage_limit: Math.max(1, Number(form.storage_limit) || DEFAULT_STORAGE_LIMIT_GB),
						auto_restart: form.auto_restart,
						auto_backup: form.auto_backup,
						auto_backup_interval: Math.max(1, Number(form.auto_backup_interval) || DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES),
						auto_agree_eula: form.auto_agree_eula,
						java_installation: form.java_installation,
						custom_flags: ['--nogui'],
						provider,
						...(hostingChoice ? { hosting_choice: hostingChoice } : {}),
					};

					const res = await invoke<InitServerResult>('initialize_server', { payload });
					if (!res.ok) {
						throw new Error(res.message || 'Failed to initialize server.');
					}
					return { res, provider, file: installed.file };
				})();

				const created = await toast
					.promise(createPromise, {
						loading: `Installing ${displayName}. This can take a few minutes...`,
						success: () => `Server "${trimmedName}" has been created`,
						error: (err) => getErrorMessage(err, `Failed to install ${displayName}.`),
					})
					.unwrap();
				const serverId = addServer(
					buildCreatedServer(
						{
							...form,
							file: created.file,
							provider: created.provider,
							directory,
							create_directory_if_missing: true,
						},
						created.res,
					),
				);
				// The server exists now: a failure here is a toast, never a failed create.
				await applyHostingChoice({ directory, choice: hostingChoice, upnpAutoForward });
				setCreatedServerId(serverId);
				setSlide(DONE_SLIDE_INDEX);
			} catch (err) {
				setError(getErrorMessage(err, `Failed to install ${displayName}.`));
			} finally {
				setIsSubmitting(false);
			}
			return;
		}

		const file = form.file.trim();
		if (!file) {
			setError('Please choose a server jar file.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.version);
			return;
		}

		if (!file.toLowerCase().endsWith('.jar')) {
			setError('Server file must be a .jar file.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.version);
			return;
		}

		const fileValidation = await invoke<PathValidationResult>('validate_path', { path: file }).catch(
			() => null,
		);
		if (!fileValidation?.exists || !fileValidation.isFile) {
			setError('Please choose a valid server jar file.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.version);
			return;
		}

		if (!form.provider) {
			setError('Provider details are required. Select provider metadata before continuing.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.version);
			return;
		}

		const provider = {
			...form.provider,
			file,
		};

		if (!provider.minecraft_version.trim() || !provider.provider_version.trim()) {
			setError('Provider metadata must include minecraft and provider version details.');
			setSlide(CREATE_SERVER_SLIDE_INDEX.version);
			return;
		}

		setIsSubmitting(true);
		try {
			const payload: InitServerPayload = {
				directory,
				create_directory_if_missing: true,
				file,
				ram: clampRamGb(form.ram),
				ram_mode: form.ram_mode,
				storage_limit: Math.max(1, Number(form.storage_limit) || DEFAULT_STORAGE_LIMIT_GB),
				auto_restart: form.auto_restart,
				auto_backup: form.auto_backup,
				auto_backup_interval: Math.max(1, Number(form.auto_backup_interval) || DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES),
				auto_agree_eula: createServerNeedsEula(provider) && form.auto_agree_eula,
				java_installation: form.java_installation,
				// GUI-capable servers (vanilla/plugin) ship with --nogui by default;
				// proxies have no GUI. Written into mserve.json as an editable default.
				custom_flags: isProxyProvider(provider) ? [] : ['--nogui'],
				provider,
				...(hostingChoice ? { hosting_choice: hostingChoice } : {}),
			};

			const initializePromise = (async () => {
				const res = await invoke<InitServerResult>('initialize_server', { payload });
				if (!res.ok) {
					throw new Error(res.message || 'Failed to initialize server.');
				}
				return res;
			})();

			const result = await toast
				.promise(initializePromise, {
					loading: 'Creating server...',
					success: () => `Server "${trimmedName}" has been created`,
					error: (err) => getErrorMessage(err, 'Failed to create server.'),
				})
				.unwrap();
			const serverId = addServer(
				buildCreatedServer(
					{
						...form,
						directory,
						create_directory_if_missing: true,
					},
					result,
				),
			);
			// The server exists now: a failure here is a toast, never a failed create.
			await applyHostingChoice({ directory, choice: hostingChoice, upnpAutoForward });
			setCreatedServerId(serverId);
			setSlide(DONE_SLIDE_INDEX);
		} catch (err) {
			const message = getErrorMessage(err, 'Failed to initialize server.');
			setError(message);
		} finally {
			setIsSubmitting(false);
		}
	}, [
		addServer,
		form,
		hostingChoice,
		isResolvingServersRootPath,
		modpack,
		serverName,
		servers,
		serversRootPath,
		setCreatedServerId,
		setError,
		setIsSubmitting,
		setModpackInstallProgress,
		setSlide,
		upnpAutoForward,
		user.java_installation_default,
		waitForRuntimes,
	]);

};
