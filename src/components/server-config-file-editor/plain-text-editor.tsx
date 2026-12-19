import React from 'react';

import { Textarea } from '@/components/ui/textarea';

import { EditorError, EditorHeader, LoadingFileContents, NetworkingDisclaimer } from './layout';
import { validatePlainTextContent } from './text-validation';
import type { ServerConfigFileEditorProps } from './types';
import { useManagedConfigFile } from './use-managed-config-file';

const PlainTextConfigFileEditor: React.FC<ServerConfigFileEditorProps> = (props) => {
	const { definition } = props;
	const [content, setContent] = React.useState('');
	const [originalContent, setOriginalContent] = React.useState('');

	const isDirty = content !== originalContent;
	const { isLoading, isLocked, isPending, error, setError, reload, flush, retry, status } = useManagedConfigFile({
		...props,
		isDirty,
		snapshot: content,
		applyContent: (loaded) => {
			setContent(loaded);
			setOriginalContent(loaded);
		},
		buildContent: () => {
			validatePlainTextContent(content, definition.format);
			return content;
		},
	});

	return (
		<div className='space-y-6'>
			<EditorHeader
				status={status}
				onRetry={() => void retry()}
				onReload={reload}
				disabled={isLocked}
				pending={isPending}
			/>
			<NetworkingDisclaimer definition={definition} />
			{isLoading ? (
				<LoadingFileContents />
			) : (
				<Textarea
					className='min-h-120 font-mono text-sm'
					value={content}
					onChange={(event) => {
						setContent(event.target.value);
						setError(null);
					}}
					onBlur={flush}
					disabled={isLocked}
					spellCheck={false}
				/>
			)}
			<EditorError message={error} />
		</div>
	);
};

export default PlainTextConfigFileEditor;
