import type { ServerContentItem } from '@/data/servers';

export type ItemType = 'plugin' | 'mod' | 'world' | 'datapack';

export type Item = ServerContentItem;

/** What `preview_server_item_upload` reports: the names an upload installs and which already exist. */
export type UploadPreview = { names: string[]; replaces: string[] };

/** A pending "replace existing worlds?" question; `resolve` gets the user's answer. */
export type ReplacePrompt = UploadPreview & { sourceName: string; resolve: (confirmed: boolean) => void };
