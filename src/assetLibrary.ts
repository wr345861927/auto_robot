import type { AssetDefinition } from './types';

export interface AssetFolder {
    key: string;
    path: string;
    name: string;
    total: number;
    ready: number;
    children: AssetFolder[];
}

export function assetLabel(asset: AssetDefinition): string {
    return asset.folderPath ? `${asset.folderPath}/${asset.name}` : asset.name;
}

export function assetMatches(asset: AssetDefinition, term: string): boolean {
    const query = term.trim().replaceAll('\\', '/').toLowerCase();
    return !query || assetLabel(asset).toLowerCase().includes(query);
}

export function parentFolder(path: string): string {
    return path.slice(0, Math.max(0, path.lastIndexOf('/')));
}

export function buildFolderTree(paths: string[], assets: AssetDefinition[]): Map<string, AssetFolder> {
    const folders = new Map<string, AssetFolder>();
    function ensure(path: string): AssetFolder {
        const existing = folders.get(path);
        if (existing) {
            return existing;
        }
        const node: AssetFolder = {
            key: path || '/',
            path,
            name: path.slice(path.lastIndexOf('/') + 1) || '根目录',
            total: 0,
            ready: 0,
            children: [],
        };
        folders.set(path, node);
        if (path) {
            ensure(parentFolder(path)).children.push(node);
        }
        return node;
    }
    const root = ensure('');
    for (const path of paths) {
        ensure(path);
    }
    for (const asset of assets) {
        const folder = ensure(asset.folderPath || '');
        folder.total++;
        if (asset.calibrated) {
            folder.ready++;
        }
    }
    const order = new Intl.Collator('zh-CN', { numeric: true });
    function summarize(folder: AssetFolder): void {
        folder.children.sort((a, b) => order.compare(a.name, b.name));
        for (const child of folder.children) {
            summarize(child);
            folder.total += child.total;
            folder.ready += child.ready;
        }
    }
    summarize(root);
    return folders;
}
