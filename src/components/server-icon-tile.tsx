import * as React from 'react';
import { toast } from 'sonner';

import { ServerIconPicker } from '@/components/server-icon-picker';
import { loadServerIcon, setServerIconFromPath } from '@/lib/server-icon';
import { getErrorMessage } from '@/lib/utils';

type ServerIconTileProps = {
	/** The server whose `server-icon.png` this shows and sets. */
	directory: string;
	disabled?: boolean;
	/** Called after a new icon was saved. */
	onChanged?: () => void;
	/** The success toast. Pass `null` for none. */
	successMessage?: string | null;
	/** The error toast when the image could not be used; the reason follows it. */
	errorMessage?: string;
	className?: string;
};

/**
 * The server's icon (`server-icon.png`) as a 64×64 tile, like in the multiplayer
 * list. Click it to choose an image or drop one on it: the image is cropped,
 * scaled and saved at once, so the tile always shows what is on disk. Used
 * wherever an editor shows the server list entry (the MOTD editors).
 */
export const ServerIconTile: React.FC<ServerIconTileProps> = ({
	directory,
	disabled = false,
	onChanged,
	successMessage = 'Server icon saved. Players see it the next time the server starts.',
	errorMessage = 'Could not set the server icon.',
	className,
}) => {
	const [iconUrl, setIconUrl] = React.useState<string | null>(null);
	const [isBusy, setIsBusy] = React.useState(false);

	React.useEffect(() => {
		let cancelled = false;
		setIconUrl(null);
		loadServerIcon(directory)
			.then((url) => !cancelled && setIconUrl(url))
			.catch(() => !cancelled && setIconUrl(null));
		return () => {
			cancelled = true;
		};
	}, [directory]);

	const handlePickPath = React.useCallback(
		async (path: string) => {
			setIsBusy(true);
			try {
				await setServerIconFromPath(directory, path);
				setIconUrl(await loadServerIcon(directory));
				if (successMessage) toast.success(successMessage);
				onChanged?.();
			} catch (err) {
				toast.error(getErrorMessage(err, errorMessage));
			} finally {
				setIsBusy(false);
			}
		},
		[directory, errorMessage, onChanged, successMessage],
	);

	return (
		<ServerIconPicker
			iconUrl={iconUrl}
			onPickPath={(path) => void handlePickPath(path)}
			disabled={disabled}
			busy={isBusy}
			className={className}
		/>
	);
};
