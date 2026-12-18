import React from 'react';
import {
	AlertDialog,
	AlertDialogAction,
	AlertDialogCancel,
	AlertDialogContent,
	AlertDialogDescription,
	AlertDialogFooter,
	AlertDialogHeader,
	AlertDialogTitle,
} from '@/components/ui/alert-dialog';
import type { ReplacePrompt } from './types';

/** `"a"`, `"a" and "b"`, `"a", "b" and "c"`. */
const quoteList = (names: string[]) => {
	const quoted = names.map((name) => `"${name}"`);
	return quoted.length <= 1 ? quoted.join('') : `${quoted.slice(0, -1).join(', ')} and ${quoted[quoted.length - 1]}`;
};

type ReplaceWorldsDialogProps = {
	prompt: ReplacePrompt | null;
	onSettle: (confirmed: boolean) => void;
};

/** Asks before an uploaded world replaces existing ones. */
export const ReplaceWorldsDialog: React.FC<ReplaceWorldsDialogProps> = ({ prompt, onSettle }) => (
	<AlertDialog open={prompt !== null} onOpenChange={(open) => !open && onSettle(false)}>
		<AlertDialogContent>
			<AlertDialogHeader>
				<AlertDialogTitle>
					{prompt?.replaces.length === 1
						? `Replace "${prompt.replaces[0]}"?`
						: `Replace ${prompt?.replaces.length ?? 0} worlds?`}
				</AlertDialogTitle>
				<AlertDialogDescription>
					{prompt &&
						`${
							prompt.names.length > 1
								? `"${prompt.sourceName}" holds the world folders ${quoteList(prompt.names)}, which are installed under those names.`
								: `"${prompt.sourceName}" is installed as ${quoteList(prompt.names)}.`
						} The existing ${prompt.replaces.length === 1 ? 'world' : 'worlds'} ${quoteList(prompt.replaces)} will be moved to the recycling bin.`}
				</AlertDialogDescription>
			</AlertDialogHeader>
			<AlertDialogFooter>
				<AlertDialogCancel>Cancel</AlertDialogCancel>
				<AlertDialogAction variant='destructive-secondary' onClick={() => onSettle(true)}>
					Replace
				</AlertDialogAction>
			</AlertDialogFooter>
		</AlertDialogContent>
	</AlertDialog>
);
