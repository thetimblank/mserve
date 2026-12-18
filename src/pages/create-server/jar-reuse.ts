import type { DownloadedJar, JarVersionRow } from '@/lib/jar-download-service';

/**
 * What Continue does for the picked version row:
 * - `reuse`: this row already produced the jar the form still points at
 * - `replace`: another row (or a hand-picked file) took over, so the old temp jar goes first
 * - `download`: nothing downloaded yet
 */
export type JarDownloadDecision = 'download' | 'reuse' | 'replace';

const samePath = (left: string, right: string) => left.replace(/\\/g, '/') === right.replace(/\\/g, '/');

export const decideJarDownload = (
	row: JarVersionRow,
	downloaded: DownloadedJar | null,
	currentFile: string,
): JarDownloadDecision => {
	if (!downloaded) return 'download';
	const sameRow = downloaded.row.id === row.id && downloaded.provider === row.providerId;
	return sameRow && samePath(downloaded.path, currentFile.trim()) ? 'reuse' : 'replace';
};
