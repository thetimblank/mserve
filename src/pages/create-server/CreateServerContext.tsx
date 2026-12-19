import * as React from 'react';
import { useNavigate } from 'react-router-dom';
import { useServers } from '@/data/servers';
import { useUser } from '@/data/user';
import { useStorageRecommendation } from '@/hooks/use-storage-recommendation';
import type { HostingChoice } from '@/lib/hosting-choice';
import { discardDownloadedJarFile, type DownloadedJar } from '@/lib/jar-download-service';
import type { Provider } from '@/lib/mserve-schema';
import { type ModpackInstallProgressEvent } from '@/lib/modrinth-service';
import { type ServerSetupFormData } from '@/lib/mserve-sync';
import { createProvider } from '@/lib/server-provider';
import { getDefaultServersRootPath } from '@/lib/server-root-path';
import {
	CREATE_SERVER_SLIDE_INDEX,
	getCreateServerCurrentStep,
	getCreateServerNextSlide,
	getCreateServerPreviousSlide,
	getCreateServerStepSlides,
	getCreateServerVisibleSlide,
	isSameProviderChoice,
	type ProviderChoice,
} from './create-server-flow';
import {
	createWizardForm,
	DEFAULT_FORM,
	isFormDirty,
	joinPath,
	type ModpackSelection,
} from './create-server-form';

const DONE_SLIDE_INDEX = CREATE_SERVER_SLIDE_INDEX.done;

import { useRunCreateServer } from './use-run-create-server';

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
	/**
	 * The temporary jar downloaded for the picked version row, if any. The version
	 * slide reuses it when the same row is picked again.
	 */
	downloadedJar: DownloadedJar | null;
	setDownloadedJar: (jar: DownloadedJar | null) => void;
	/** Deletes the downloaded jar (a different row, provider or modpack took over). */
	discardDownloadedJar: () => void;
	/** The provider slide's pick; the version slide lists versions for it. */
	providerChoice: ProviderChoice | null;
	/**
	 * Picks a provider (or modpacks). Switching to a different one drops the jar
	 * and modpack picked for the previous choice; re-picking the same one keeps them.
	 */
	chooseProvider: (choice: ProviderChoice) => void;
	/** The connect slide's pick: how others will reach the server (`null` until picked). */
	hostingChoice: HostingChoice | null;
	setHostingChoice: (choice: HostingChoice) => void;
	/** Port forwarding: let mserve forward the port on the router (UPnP). On by default. */
	upnpAutoForward: boolean;
	setUpnpAutoForward: (enabled: boolean) => void;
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
	const [downloadedJar, setDownloadedJarState] = React.useState<DownloadedJar | null>(null);
	// Read by the callbacks that delete the jar, which must keep one identity.
	const downloadedJarRef = React.useRef<DownloadedJar | null>(null);
	// The storage limit is prefilled from the drive until the user picks one.
	const [storageLimitTouched, setStorageLimitTouched] = React.useState(false);
	const [hostingChoice, setHostingChoiceState] = React.useState<HostingChoice | null>(null);
	const [upnpAutoForward, setUpnpAutoForwardState] = React.useState(true);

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

	const setHostingChoice = React.useCallback((choice: HostingChoice) => {
		setHostingChoiceState(choice);
		setHasStarted(true);
	}, []);

	const setUpnpAutoForward = React.useCallback((enabled: boolean) => {
		setUpnpAutoForwardState(enabled);
		setHasStarted(true);
	}, []);

	const setServerName = React.useCallback((value: string) => {
		setServerNameState(value);
		setHasStarted(true);
	}, []);

	const setDownloadedJar = React.useCallback((jar: DownloadedJar | null) => {
		downloadedJarRef.current = jar;
		setDownloadedJarState(jar);
	}, []);

	/** Forgets the downloaded jar and deletes its file; `form.file` is left to the caller. */
	const releaseDownloadedJar = React.useCallback(() => {
		const jar = downloadedJarRef.current;
		if (!jar) return null;
		downloadedJarRef.current = null;
		setDownloadedJarState(null);
		void discardDownloadedJarFile(jar.path);
		return jar;
	}, []);

	const discardDownloadedJar = React.useCallback(() => {
		const jar = releaseDownloadedJar();
		// The form must not keep pointing at a file that is gone.
		if (jar) setForm((prev) => (prev.file === jar.path ? { ...prev, file: '' } : prev));
	}, [releaseDownloadedJar]);

	const setModpack = React.useCallback(
		(selection: ModpackSelection | null) => {
			setModpackState(selection);
			setHasStarted(true);
			if (selection) {
				// The modpack install determines the launch file and provider, so any
				// previously selected jar no longer applies.
				discardDownloadedJar();
				providerRef.current = null;
				setForm((prev) => ({ ...prev, file: '', provider: null }));
			}
		},
		[discardDownloadedJar],
	);

	const chooseProvider = React.useCallback(
		(choice: ProviderChoice) => {
			setHasStarted(true);
			const changed = !isSameProviderChoice(providerChoiceRef.current, choice);
			providerChoiceRef.current = choice;
			setProviderChoice(choice);
			// Re-picking the same choice keeps the jar, modpack, and Java picked for it.
			if (!changed) return;
			discardDownloadedJar();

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
		},
		[discardDownloadedJar],
	);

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
		releaseDownloadedJar();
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
		setHostingChoiceState(null);
		setUpnpAutoForwardState(true);
	}, [releaseDownloadedJar]);

	const goToCreatedServer = React.useCallback(() => {
		if (!createdServerId) return;
		const targetId = createdServerId;
		resetDraft();
		navigate(`/servers/${encodeURIComponent(targetId)}`);
	}, [createdServerId, navigate, resetDraft]);

	const runCreateServer = useRunCreateServer({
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
	});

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

	// The jar was copied into the new server, so the temporary download is spent.
	React.useEffect(() => {
		if (createdServerId) releaseDownloadedJar();
	}, [createdServerId, releaseDownloadedJar]);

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
				isFormDirty(form, serverName) ||
				storageLimitTouched ||
				modpack !== null ||
				providerChoice !== null ||
				hostingChoice !== null,
			createdServerId,
			error,
			isSubmitting,
			modpack,
			modpackInstallProgress,
			setModpack,
			downloadedJar,
			setDownloadedJar,
			discardDownloadedJar,
			providerChoice,
			chooseProvider,
			hostingChoice,
			setHostingChoice,
			upnpAutoForward,
			setUpnpAutoForward,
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
			downloadedJar,
			setDownloadedJar,
			discardDownloadedJar,
			providerChoice,
			chooseProvider,
			hostingChoice,
			setHostingChoice,
			upnpAutoForward,
			setUpnpAutoForward,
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
