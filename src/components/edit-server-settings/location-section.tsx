import React from 'react';
import { FolderOpen } from 'lucide-react';
import { Button } from '@/components/ui/button';
import { Input } from '@/components/ui/input';
import { examplePaths } from '@/lib/platform';
import { SettingsRow } from '../settings/settings-row';
import { useEditServerSettings } from './context';
import { SectionShell, SettingsErrorNote } from './section-shell';

export const LocationSettingsSection: React.FC = () => {
	const { settingsForm, updateSettingsField, pickNewDirectory } = useEditServerSettings();
	return (
		<SectionShell needsStopped>
			<SettingsRow
				title='Server folder'
				htmlFor='edit-new-location'
				description='The folder is moved when you save.'>
				<div className='space-y-2'>
					<div className='flex gap-2'>
						<Input
							id='edit-new-location'
							placeholder={examplePaths.serverDirectory}
							value={settingsForm.new_directory}
							onChange={(event) => updateSettingsField('new_directory', event.target.value)}
						/>
						<Button type='button' variant='secondary' onClick={pickNewDirectory}>
							<FolderOpen /> Browse
						</Button>
					</div>
					<SettingsErrorNote />
				</div>
			</SettingsRow>
		</SectionShell>
	);
};
