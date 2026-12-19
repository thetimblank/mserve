import React from 'react';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import { FolderInput, FolderOpen } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { examplePaths } from '@/lib/platform';
import { getErrorMessage } from '@/lib/utils';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell, SettingsErrorNote } from './section-shell';

/** Moving the folder is an action, not an edit: it waits for the Move button (or Enter). */
export const LocationSettingsSection: React.FC = () => {
	const { server, moveServerDirectory, isFormLocked, isOffline } = useEditServerSettings();
	const [draft, setDraft] = React.useState(server.directory);
	const [pickerError, setPickerError] = React.useState<string | null>(null);
	React.useEffect(() => setDraft(server.directory), [server.directory]);

	const canMove = isOffline && !isFormLocked && draft.trim().length > 0 && draft.trim() !== server.directory;
	const handleMove = () => {
		if (canMove) moveServerDirectory(draft);
	};

	const pickNewDirectory = async () => {
		try {
			const selected = await openDialog({
				directory: true,
				multiple: false,
				title: 'Choose new server directory location',
			});
			if (typeof selected === 'string') {
				setDraft(selected);
				setPickerError(null);
			}
		} catch (err) {
			setPickerError(getErrorMessage(err, 'Could not open directory picker.'));
		}
	};

	return (
		<SectionShell needsStopped>
			<SettingsRow
				title='Server folder'
				htmlFor='edit-new-location'
				description='Choose where the server folder lives, then move it there.'>
				<div className='space-y-2'>
					<div className='flex gap-2'>
						<Input
							id='edit-new-location'
							placeholder={examplePaths.serverDirectory}
							value={draft}
							onChange={(event) => setDraft(event.target.value)}
							onKeyDown={(event) => {
								if (event.key === 'Enter') handleMove();
							}}
						/>
						<Button type='button' variant='secondary' onClick={() => void pickNewDirectory()}>
							<FolderOpen /> Browse
						</Button>
						<Button type='button' onClick={handleMove} disabled={!canMove}>
							<FolderInput /> Move
						</Button>
					</div>
					{pickerError && <p className='text-sm text-destructive'>{pickerError}</p>}
					<SettingsErrorNote />
				</div>
			</SettingsRow>
		</SectionShell>
	);
};
