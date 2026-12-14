import * as React from 'react';
import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { useNavigate } from 'react-router-dom';
import { toast } from 'sonner';
import { useJavaRuntimes } from '@/data/java-runtimes';
import { useServers, type Server } from '@/data/servers';
import { useUser } from '@/data/user';
import { useStorageRecommendation } from '@/hooks/use-storage-recommendation';
import { installLoaderServer } from '@/lib/jar-download-service';
import { resolveServerJavaExecutable } from '@/lib/java-resolution';
import { buildCreatedServer } from '@/lib/mserve-server-mapper';
import type { Provider } from '@/lib/mserve-schema';
import {
	installModrinthModpack,
	type ModpackInstallProgressEvent,
	type ModrinthVersion,
} from '@/lib/modrinth-service';
import {
	createDefaultServerSetupForm,
	type InitServerPayload,
	type InitServerResult,
	type ServerSetupFormData,
} from '@/lib/mserve-sync';
import { clampRamGb } from '@/lib/ram-utils';
import { createProvider, getProviderDisplayName, isProxyProvider } from '@/lib/server-provider';
import { getDefaultServersRootPath } from '@/lib/server-root-path';
import {
	CREATE_SERVER_SLIDE_INDEX,
	createServerNeedsEula,
	createServerRunsInstaller,
	getCreateServerCurrentStep,
	getCreateServerNextSlide,
	getCreateServerPreviousSlide,
	getCreateServerStepSlides,
	getCreateServerVisibleSlide,
	isSameProviderChoice,
	type ProviderChoice,
} from './create-server-flow';
import { getErrorMessage } from '@/lib/utils';
import { DEFAULT_AUTO_BACKUP_INTERVAL_MINUTES, DEFAULT_STORAGE_LIMIT_GB } from '@/lib/mserve-consts';

export type PathValidationResult = {
	exists: boolean;
	isDirectory: boolean;
	isFile: boolean;
};

/** A Modrinth modpack version the user picked on the version slide. */
type ModpackSelection = {
	projectId: string;
	slug: string;
	title: string;
	pageUrl: string;
	version: ModrinthVersion;
};

const DONE_SLIDE_INDEX = CREATE_SERVER_SLIDE_INDEX.done;
/**
 * The wizard's starting form. The EULA starts unaccepted: the Review slide's
 * checkbox is the user agreeing to it, so it can't come pre-ticked.
 */
const createWizardForm = (): ServerSetupFormData => ({
	...createDefaultServerSetupForm(),
	auto_agree_eula: false,
});
const DEFAULT_FORM = createWizardForm();

const sameArray = (left: string[], right: string[]) => {
	if (left.length !== right.length) return false;
	return left.every((value, index) => value === right[index]);
};

const normalizeName = (value: string) => value.trim().toLowerCase();

/** The server with this name (case-insensitive), if one exists. */
export const findServerByName = (servers: Pick<Server, 'name'>[], name: string) => {
	const normalized = normalizeName(name);
	if (!normalized) return null;
	return servers.find((server) => normalizeName(server.name) === normalized) ?? null;
};

/** Why a server name can't be used, or `null` when it's fine (before checking the disk). */
export const validateServerName = (name: string, servers: Pick<Server, 'name'>[]): string | null => {
	const trimmed = name.trim();
	if (!trimmed) return 'Enter a name for the server.';
	if (/[/\\]/.test(trimmed)) return "The name can't include / or \\.";
	const existing = findServerByName(servers, trimmed);
	if (existing) return `You already have a server named "${existing.name}".`;
	return null;
};

const joinPath = (basePath: string, name: string) => {
	const base = basePath.trim();
	const trimmedName = name.trim();
	if (!base || !trimmedName) return '';
	if (base.endsWith('\\') || base.endsWith('/')) {
		return `${base}${trimmedName}`;
	}
	const separator = base.includes('\\') ? '\\' : '/';
	return `${base}${separator}${trimmedName}`;
};

const isFormDirty = (form: ServerSetupFormData, serverName: string) => {
	if (serverName.trim().length > 0) return true;
	if (form.file !== DEFAULT_FORM.file) return true;
	if (form.ram !== DEFAULT_FORM.ram) return true;
	if (form.ram_mode !== DEFAULT_FORM.ram_mode) return true;
	if (form.auto_restart !== DEFAULT_FORM.auto_restart) return true;
	if (!sameArray(form.auto_backup, DEFAULT_FORM.auto_backup)) return true;
	if (form.auto_backup_interval !== DEFAULT_FORM.auto_backup_interval) return true;
	if (form.auto_agree_eula !== DEFAULT_FORM.auto_agree_eula) return true;
	if (form.java_installation !== DEFAULT_FORM.java_installation) return true;
	if (JSON.stringify(form.provider) !== JSON.stringify(DEFAULT_FORM.provider)) return true;
	return false;
};

type CreateServerContextValue = {
	form: ServerSetupFormData;
	serverName: string;
	serversRootPath: string;
	isResolvingServersRootPath: boolean;
	resolvedDirectory: string;
	slide: number;
	activeSlide: number;
	doneSlideIndex: number;
	totalSteps: number;
	currentStep: number;
	showBackButton: boolean;
	showStepIndicator: boolean;
	hasStarted: boolean;
	isDirty: boolean;
	createdServerId: string | null;
	error: string | null;
	isSubmitting: boolean;
	modpack: ModpackSelection | null;
	modpackInstallProgress: ModpackInstallProgressEvent | null;
	setModpack: (selection: ModpackSelection | null) => void;
	/** The provider slide's pick; the version slide lists versions for it. */
	providerChoice: ProviderChoice | null;
	/**
	 * Picks a provider (or modpacks). Switching to a different one drops the jar
	 * and modpack picked for the previous choice; re-picking the same one keeps them.
	 */
	chooseProvider: (choice: ProviderChoice) => void;
	updateField: <K extends keyof ServerSetupFormData>(key: K, value: ServerSetupFormData[K]) => void;
	setServerName: (value: string) => void;
	setSlide: (slide: number) => void;
	nextSlide: () => void;
	prevSlide: () => void;
	continueToNext: () => void;
	startFlow: () => void;
	setCreatedServerId: (serverId: string | null) => void;
	setError: (message: string | null) => void;
	clearError: () => void;
	createServer: () => Promise<void>;
	goToCreatedServer: () => void;
	resetDraft: () => void;
};

const CreateServerContext = React.createContext<CreateServerContextValue | undefined>(undefined);

export const CreateServerProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
	const navigate = useNavigate();
	const { servers, addServer } = useServers();
	const { user, updateUserField } = useUser();
	const [form, setForm] = React.useState<ServerSetupFormData>(DEFAULT_FORM);
	// The slide navigation reads the provider synchronously (it decides which
	// steps exist), so it's mirrored in a ref alongside `form.provider`.
	const providerRef = React.useRef<Provider | null>(DEFAULT_FORM.provider);
	const [serverName, setServerNameState] = React.useState('');
	const [serversRootPath, setServersRootPath] = React.useState('');
	const [isResolvingServersRootPath, setIsResolvingServersRootPath] = React.useState(true);
	const [slide, setSlide] = React.useState(0);
	const [hasStarted, setHasStarted] = React.useState(false);
	const [createdServerId, setCreatedServerId] = React.useState<string | null>(null);
	const [error, setError] = React.useState<string | null>(null);
	const [isSubmitting, setIsSubmitting] = React.useState(false);
	const [modpack, setModpackState] = React.useState<ModpackSelection | null>(null);
	const [modpackInstallProgress, setModpackInstallProgress] =
		React.useState<ModpackInstallProgressEvent | null>(null);
	const [providerChoice, setProviderChoice] = React.useState<ProviderChoice | null>(null);
	// Read synchronously by chooseProvider to tell a re-pick from a switch.
	const providerChoiceRef = React.useRef<ProviderChoice | null>(null);
	// The storage limit is prefilled from the drive until the user picks one.
	const [storageLimitTouched, setStorageLimitTouched] = React.useState(false);
	const { runtimes: javaRuntimes } = useJavaRuntimes();

	React.useEffect(() => {
		const configuredRootPath = user.servers_root_path.trim();
		if (configuredRootPath) {
			setServersRootPath(configuredRootPath);
			setIsResolvingServersRootPath(false);
			return;
		}

		let active = true;
		setIsResolvingServersRootPath(true);
		void getDefaultServersRootPath()
			.then((path) => {
				if (!active) return;
				setServersRootPath(path);
				updateUserField('servers_root_path', path);
			})
			.catch(() => {
				if (!active) return;
				setServersRootPath('');
			})
			.finally(() => {
				if (!active) return;
				setIsResolvingServersRootPath(false);
			});

		return () => {
			active = false;
		};
	}, [updateUserField, user.servers_root_path]);

	const resolvedDirectory = React.useMemo(
		() => joinPath(serversRootPath, serverName),
		[serverName, serversRootPath],
	);

	// Backups live in the new server's folder, on the drive of the servers root.
	const { recommendation: storageRecommendation } = useStorageRecommendation(serversRootPath);
	const recommendedStorageLimitGb = storageRecommendation?.recommendedGb ?? null;
	React.useEffect(() => {
		if (storageLimitTouched || recommendedStorageLimitGb === null) return;
		setForm((previous) =>
			previous.storage_limit === recommendedStorageLimitGb
				? previous
				: { ...previous, storage_limit: recommendedStorageLimitGb },
		);
	}, [form.storage_limit, recommendedStorageLimitGb, storageLimitTouched]);

	const activeSlide = React.useMemo(
		() => getCreateServerVisibleSlide(slide, form.provider),
		[form.provider, slide],
	);

	React.useEffect(() => {
		setForm((previous) => ({
			...previous,
			directory: resolvedDirectory,
			create_directory_if_missing: true,
		}));
	}, [resolvedDirectory]);

	const updateField = React.useCallback(
		<K extends keyof ServerSetupFormData>(key: K, value: ServerSetupFormData[K]) => {
			if (key === 'provider') {
				providerRef.current = value as Provider;
			}
			if (key === 'storage_limit') {
				setStorageLimitTouched(true);
			}
			setForm((prev) => ({ ...prev, [key]: value }));
			setHasStarted(true);
		},
		[],
	);

	const setServerName = React.useCallback((value: string) => {
		setServerNameState(value);
		setHasStarted(true);
	}, []);

	const setModpack = React.useCallback((selection: ModpackSelection | null) => {
		setModpackState(selection);
		setHasStarted(true);
		if (selection) {
			// The modpack install determines the launch file and provider, so any
			// previously selected jar no longer applies.
			providerRef.current = null;
			setForm((prev) => ({ ...prev, file: '', provider: null }));
		}
	}, []);

	const chooseProvider = React.useCallback((choice: ProviderChoice) => {
		setHasStarted(true);
		const changed = !isSameProviderChoice(providerChoiceRef.current, choice);
		providerChoiceRef.current = choice;
		setProviderChoice(choice);
		// Re-picking the same choice keeps the jar, modpack, and Java picked for it.
		if (!changed) return;

		if (choice.source === 'modpack') {
			// The modpack install determines the launch file and provider.
			providerRef.current = null;
			setForm((prev) => ({ ...prev, file: '', provider: null, java_installation: '' }));
			return;
		}

		// A provider template up front lets the step count (proxies skip backups
		// and the EULA) and the manual jar fields follow the pick before a download.
		const provider = createProvider(choice.provider);
		providerRef.current = provider;
		setModpackState(null);
		setForm((prev) => ({ ...prev, file: '', provider, java_installation: '' }));
	}, []);

	const nextSlide = React.useCallback(() => {
		setHasStarted(true);
		setSlide((prev) => getCreateServerNextSlide(prev, providerRef.current));
	}, []);

	const prevSlide = React.useCallback(() => {
		setSlide((prev) => getCreateServerPreviousSlide(prev, providerRef.current));
	}, []);

	const clearError = React.useCallback(() => {
		setError(null);
	}, []);

	const continueToNext = React.useCallback(() => {
		clearError();
		nextSlide();
	}, [clearError, nextSlide]);

	const startFlow = React.useCallback(() => {
		setHasStarted(true);
		setSlide(CREATE_SERVER_SLIDE_INDEX.directory);
	}, []);

	const resetDraft = React.useCallback(() => {
		setForm(createWizardForm());
		providerRef.current = DEFAULT_FORM.provider;
		setServerNameState('');
		setSlide(CREATE_SERVER_SLIDE_INDEX.intro);
		setHasStarted(false);
		setCreatedServerId(null);
		setError(null);
		setIsSubmitting(false);
		setModpackState(null);
		setModpackInstallProgress(null);
		setProviderChoice(null);
		providerChoiceRef.current = null;
		setStorageLimitTouched(false);
	}, []);

	const goToCreatedServer = React.useCallback(() => {
		if (!createdServerId) return;
		const targetId = createdServerId;
		resetDraft();
		navigate(`/servers/${encodeURIComponent(targetId)}`);
	}, [createdServerId, navigate, resetDraft]);

	const runCreateServer = React.useCallback(async () => {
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
				const javaExecutable =
					form.java_installation.trim() ||
					([...javaRuntimes].sort((a, b) => b.majorVersion - a.majorVersion)[0]?.executablePath ??
						null);

				const installPromise = installModrinthModpack({
					directory,
					version: modpack.version,
					javaExecutable,
					installId,
				});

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
			// The installer runs on the Java the server will start with.
			const java = resolveServerJavaExecutable({
				provider: picked,
				javaInstallation: form.java_installation,
				globalDefault: user.java_installation_default,
				runtimes: javaRuntimes,
			});

			setIsSubmitting(true);
			try {
				const createPromise = (async () => {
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
		isResolvingServersRootPath,
		javaRuntimes,
		modpack,
		serverName,
		servers,
		serversRootPath,
		user.java_installation_default,
	]);

	// `isSubmitting` only disables the button after a re-render, and the run sets
	// it after awaiting the folder check, so a double-click would start two runs
	// into the same folder. The ref blocks the second one synchronously, and
	// setting `isSubmitting` up front locks the wizard during the checks too.
	const createInFlightRef = React.useRef(false);
	const createServer = React.useCallback(async () => {
		if (createInFlightRef.current) return;
		createInFlightRef.current = true;
		setIsSubmitting(true);
		try {
			await runCreateServer();
		} finally {
			createInFlightRef.current = false;
			setIsSubmitting(false);
		}
	}, [runCreateServer]);

	React.useEffect(() => {
		if (slide !== DONE_SLIDE_INDEX || !createdServerId) return;

		const timeout = window.setTimeout(() => {
			goToCreatedServer();
		}, 5000);

		return () => {
			window.clearTimeout(timeout);
		};
	}, [createdServerId, goToCreatedServer, slide]);

	const visibleStepSlides = React.useMemo(() => getCreateServerStepSlides(form.provider), [form.provider]);
	const totalSteps = visibleStepSlides.length;
	const currentStep = getCreateServerCurrentStep(activeSlide, form.provider);
	const showBackButton = activeSlide > CREATE_SERVER_SLIDE_INDEX.intro && activeSlide < DONE_SLIDE_INDEX;
	const showStepIndicator = showBackButton;

	const value = React.useMemo<CreateServerContextValue>(
		() => ({
			form,
			serverName,
			serversRootPath,
			isResolvingServersRootPath,
			resolvedDirectory,
			slide,
			activeSlide,
			doneSlideIndex: DONE_SLIDE_INDEX,
			totalSteps,
			currentStep,
			showBackButton,
			showStepIndicator,
			hasStarted,
			isDirty:
				isFormDirty(form, serverName) || storageLimitTouched || modpack !== null || providerChoice !== null,
			createdServerId,
			error,
			isSubmitting,
			modpack,
			modpackInstallProgress,
			setModpack,
			providerChoice,
			chooseProvider,
			updateField,
			setServerName,
			setSlide,
			nextSlide,
			prevSlide,
			continueToNext,
			startFlow,
			setCreatedServerId,
			setError,
			clearError,
			createServer,
			goToCreatedServer,
			resetDraft,
		}),
		[
			activeSlide,
			clearError,
			continueToNext,
			createServer,
			createdServerId,
			currentStep,
			error,
			form,
			goToCreatedServer,
			hasStarted,
			isResolvingServersRootPath,
			isSubmitting,
			modpack,
			modpackInstallProgress,
			setModpack,
			providerChoice,
			chooseProvider,
			nextSlide,
			prevSlide,
			resetDraft,
			resolvedDirectory,
			serverName,
			serversRootPath,
			showBackButton,
			showStepIndicator,
			slide,
			startFlow,
			storageLimitTouched,
			totalSteps,
			updateField,
			setServerName,
		],
	);

	return <CreateServerContext.Provider value={value}>{children}</CreateServerContext.Provider>;
};

export const useCreateServer = () => {
	const context = React.useContext(CreateServerContext);
	if (!context) {
		throw new Error('useCreateServer must be used within a CreateServerProvider');
	}

	return context;
};
