import React from 'react';
import { detectJavaRuntimes, type JavaRuntimeInfo } from '@/lib/java-runtime-service';
import { getErrorMessage } from '@/lib/utils';

type JavaRuntimesContextValue = {
	runtimes: JavaRuntimeInfo[];
	/** Detection warnings (non-fatal). */
	warnings: string[];
	scannedCandidates: number;
	isLoading: boolean;
	error: string | null;
	/** Re-runs detection; resolves to the fresh list (a newer scan's, if one starts meanwhile). */
	rescan: () => Promise<JavaRuntimeInfo[]>;
	/**
	 * Resolves to the detected runtimes, waiting for a detection in flight (the
	 * startup scan or a rescan). Start sites use this so a click during the scan
	 * doesn't see an empty list and offer a download. After a failed detection,
	 * each call tries one more.
	 */
	waitForRuntimes: () => Promise<JavaRuntimeInfo[]>;
};

const JavaRuntimesContext = React.createContext<JavaRuntimesContextValue | undefined>(undefined);

/**
 * Detects installed Java runtimes once for the whole app and shares them. Every
 * Java picker, the start sites, and the start-failure fallback read from here so
 * detection isn't repeated per page and a single `rescan()` (e.g. after a
 * download) refreshes everyone.
 */
export const JavaRuntimesProvider: React.FC<{ children: React.ReactNode }> = ({ children }) => {
	const [runtimes, setRuntimes] = React.useState<JavaRuntimeInfo[]>([]);
	const [warnings, setWarnings] = React.useState<string[]>([]);
	const [scannedCandidates, setScannedCandidates] = React.useState(0);
	const [isLoading, setIsLoading] = React.useState(true);
	const [error, setError] = React.useState<string | null>(null);
	// The current detection: the most recently started scan. Only it sets the state.
	const detectionRef = React.useRef<Promise<JavaRuntimeInfo[]> | null>(null);
	const detectionFailedRef = React.useRef(false);

	const rescan = React.useCallback(() => {
		setIsLoading(true);
		setError(null);
		detectionFailedRef.current = false;
		const detection: Promise<JavaRuntimeInfo[]> = detectJavaRuntimes().then(
			(result) => {
				// Superseded by a newer scan: hand its callers that one's list.
				if (detectionRef.current !== detection) return detectionRef.current ?? [];
				setRuntimes(result.runtimes);
				setWarnings(result.errors);
				setScannedCandidates(result.scannedCandidates);
				setIsLoading(false);
				return result.runtimes;
			},
			(err) => {
				if (detectionRef.current !== detection) return detectionRef.current ?? [];
				detectionFailedRef.current = true;
				setError(getErrorMessage(err, 'Failed to detect Java runtimes.'));
				setRuntimes([]);
				setIsLoading(false);
				return [];
			},
		);
		detectionRef.current = detection;
		return detection;
	}, []);

	const waitForRuntimes = React.useCallback(
		() => (detectionRef.current && !detectionFailedRef.current ? detectionRef.current : rescan()),
		[rescan],
	);

	React.useEffect(() => {
		void rescan();
	}, [rescan]);

	const value = React.useMemo<JavaRuntimesContextValue>(
		() => ({ runtimes, warnings, scannedCandidates, isLoading, error, rescan, waitForRuntimes }),
		[runtimes, warnings, scannedCandidates, isLoading, error, rescan, waitForRuntimes],
	);

	return <JavaRuntimesContext.Provider value={value}>{children}</JavaRuntimesContext.Provider>;
};

export const useJavaRuntimes = (): JavaRuntimesContextValue => {
	const context = React.useContext(JavaRuntimesContext);
	if (!context) {
		throw new Error('useJavaRuntimes must be used within a JavaRuntimesProvider');
	}
	return context;
};
