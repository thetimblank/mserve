import type {
	ManagedServerConfigFileDefinition,
} from '@/lib/server-config-files';

export type ServerConfigFileEditorProps = {
	serverDirectory: string;
	definition: ManagedServerConfigFileDefinition;
	disabled?: boolean;
	onSaved?: () => Promise<void> | void;
};

export type PropertyValues = Record<string, string>;
export type TomlRoot = Record<string, unknown>;
export type JsonRecord = Record<string, unknown>;

export type JsonRow = {
	id: string;
	values: PropertyValues;
};

export type JsonColumnKind = 'string' | 'number' | 'boolean' | 'json';

export type JsonColumn = {
	key: string;
	label: string;
	kind: JsonColumnKind;
	/** The game defines the kind, so a value of another type in the file doesn't change it. */
	fixedKind?: boolean;
	/** Value for new rows, when the kind's generic default is wrong for this file. */
	defaultValue?: string;
	/**
	 * `main` columns show in the table row; `details` ones (the default) in the
	 * expandable row under it, so the table never scrolls sideways.
	 */
	placement?: 'main' | 'details';
	/** Sorts the main columns (file order otherwise). */
	mainOrder?: number;
	/** Tailwind width for a main column; one without takes the free space. */
	widthClass?: string;
	/** The full meaning of a short header. */
	tooltip?: string;
	/** Monospace with a copy button (UUIDs). */
	copyable?: boolean;
	placeholder?: string;
};

export type TomlValueKind = 'string' | 'number' | 'boolean' | 'list' | 'json';
