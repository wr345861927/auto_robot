<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import type { AssetDefinition } from '../types';
import { assetLabel, assetMatches, buildFolderTree, parentFolder, type AssetFolder } from '../assetLibrary';
import AssetImage from './AssetImage.vue';
import Icon from './Icon.vue';

const props = defineProps<{
    assets: AssetDefinition[];
    folders?: string[];
    selection?: string[];
    multiple?: boolean;
}>();
const emit = defineEmits<{
    choose: [asset: AssetDefinition];
    scope: [assets: AssetDefinition[], label: string];
    createFolder: [];
    deleteFolder: [path: string];
}>();
const folderPath = defineModel<string>('folderPath', { default: '' });
const search = ref('');
const filter = ref<'all' | 'ready' | 'pending'>('all');
const flat = ref(false);
const list = ref<HTMLElement>();
const picking = computed(() => props.selection !== undefined);
const tree = computed(() => buildFolderTree(props.folders ?? [], props.assets));
const roots = computed(() => [tree.value.get('')!]);
const current = computed(() => tree.value.get(folderPath.value) ?? roots.value[0]);
const trail = computed(() => {
    const items: AssetFolder[] = [current.value];
    while (items[0].path) {
        items.unshift(tree.value.get(parentFolder(items[0].path))!);
    }
    return items;
});
const expandedKeys = computed(() => trail.value.map(item => item.key));
const searching = computed(() => !!search.value.trim());
const recursive = computed(() => searching.value || flat.value);
const scope = computed(() => {
    const path = current.value.path;
    return props.assets.filter(asset => {
        const folder = asset.folderPath || '';
        if (!recursive.value) {
            return folder === path;
        }
        if (path && folder !== path && !folder.startsWith(path + '/')) {
            return false;
        }
        return assetMatches(asset, search.value);
    });
});
const tabs = computed(() => {
    const total = scope.value.length;
    const ready = scope.value.filter(asset => asset.calibrated).length;
    return [
        { id: 'all', label: '全部', count: total },
        { id: 'ready', label: '已校准', count: ready },
        { id: 'pending', label: '待校准', count: total - ready },
    ] as const;
});
const rows = computed(() => scope.value.filter(asset =>
    filter.value === 'all' || (filter.value === 'ready') === asset.calibrated
));
const scopeName = computed(() => {
    if (searching.value) {
        return '当前搜索结果';
    }
    if (!recursive.value && (current.value.path || current.value.children.length)) {
        return '当前目录 · ' + (current.value.path || current.value.name);
    }
    if (current.value.path) {
        return '文件夹及子目录 · ' + current.value.path;
    }
    return filter.value === 'all' ? '' : '当前筛选';
});
const emptyFilter = computed(() => searching.value || filter.value !== 'all');

function navigate(path: string): void {
    folderPath.value = path;
    search.value = '';
    filter.value = 'all';
    flat.value = false;
}
function openFolder(node: AssetFolder): void {
    navigate(node.path);
}
watch([rows, scopeName], ([assets, label]) => {
    if (!picking.value) {
        emit('scope', assets, label);
    }
}, { immediate: true });
watch([folderPath, search, filter, flat], () => {
    list.value?.scrollTo(0, 0);
});
watch(tree, folders => {
    if (!folders.has(folderPath.value)) {
        navigate('');
    }
});
defineExpose({ navigate });
</script>

<template>
    <section class="asset-browser panel" :class="{ picking }" aria-label="素材目录浏览器">
        <aside class="folder-sidebar">
            <div class="folder-heading">
                <h3>文件夹</h3>
                <button v-if="!picking" type="button" class="new-folder text-link"
                    title="在当前目录新建空文件夹" @click="emit('createFolder')">
                    <Icon name="plus" :size="14" />新建
                </button>
            </div>
            <el-tree
                :data="roots"
                node-key="key"
                :props="{ label: 'name' }"
                :current-node-key="current.key"
                :default-expanded-keys="expandedKeys"
                :expand-on-click-node="false"
                :indent="15"
                highlight-current
                aria-label="素材文件夹"
                @node-click="openFolder"
            >
                <template #default="{ data }">
                    <span class="tree-row" :title="(data.path || data.name) + ' · ' + (data.total - data.ready) + ' 张待校准'">
                        <Icon :name="data.path ? 'folder' : 'layers'" :size="16" />
                        <span class="clip">{{ data.name }}</span>
                        <button v-if="!picking && data.path && data.path === current.path && !data.total && !data.children.length"
                            class="icon-button asset-delete" type="button" title="删除空文件夹"
                            :aria-label="'删除空文件夹 ' + data.name" @click.stop="emit('deleteFolder', data.path)">
                            <Icon name="trash" :size="15" />
                        </button>
                        <small v-else>{{ data.total }}</small>
                    </span>
                </template>
            </el-tree>
        </aside>
        <div class="folder-main">
            <div class="folder-toolbar">
                <nav class="crumbs" aria-label="当前位置">
                    <button type="button" class="icon-button up" title="上一级" aria-label="上一级"
                        :disabled="!current.path" @click="navigate(parentFolder(current.path))">
                        <Icon name="arrow" :size="16" />
                    </button>
                    <template v-for="item in trail" :key="item.key">
                        <Icon v-if="item.path" name="chevron" :size="12" />
                        <button type="button" class="clip" :title="item.path || item.name"
                            :aria-current="item === current ? 'location' : undefined" @click="openFolder(item)">
                            {{ item.name }}
                        </button>
                    </template>
                </nav>
                <el-input v-model="search" class="search-input" clearable aria-label="搜索素材名称或路径"
                    placeholder="搜索名称或路径（含子目录）">
                    <template #prefix><Icon name="search" :size="16" /></template>
                </el-input>
            </div>
            <div class="folder-toolbar filters">
                <div class="filter-tabs" role="group" aria-label="素材校准状态">
                    <button v-for="tab in tabs" :key="tab.id" type="button"
                        :class="{ active: filter === tab.id }" :aria-pressed="filter === tab.id"
                        @click="filter = tab.id">
                        {{ tab.label }} {{ tab.count }}
                    </button>
                </div>
                <el-checkbox v-if="current.children.length" :disabled="searching" @change="flat = $event === true"
                    :model-value="recursive" title="将当前目录和所有子目录的素材放在一起显示">
                    平铺子目录
                </el-checkbox>
            </div>
            <div ref="list" class="folder-list">
                <table v-if="rows.length" class="library-table asset-list" aria-label="素材列表">
                    <colgroup>
                        <col />
                        <col class="asset-col-dimensions" />
                        <col class="asset-col-status" />
                        <col v-if="!picking" class="asset-col-actions" />
                    </colgroup>
                    <thead>
                        <tr>
                            <th scope="col">名称</th>
                            <th scope="col">图片尺寸</th>
                            <th scope="col">校准状态</th>
                            <th v-if="!picking" scope="col">操作</th>
                        </tr>
                    </thead>
                    <tbody>
                        <tr v-for="asset in rows" :key="asset.id"
                            :class="{ chosen: selection?.includes(asset.id) }"
                            @click="picking && emit('choose', asset)">
                            <th scope="row">
                                <div class="asset-entry">
                                    <el-checkbox v-if="picking && multiple" :aria-label="'选择 ' + assetLabel(asset)"
                                        :model-value="selection?.includes(asset.id)" @click.stop @change="emit('choose', asset)" />
                                    <button type="button" class="asset-identity" :title="assetLabel(asset)"
                                        :aria-label="(picking ? '选择 ' : '预览素材 ') + assetLabel(asset)"
                                        :aria-pressed="picking ? selection?.includes(asset.id) : undefined"
                                        @click.stop="emit('choose', asset)">
                                        <span class="asset-thumbnail"><AssetImage :item="asset" /></span>
                                        <span class="entry-text">
                                            <strong>{{ asset.name }}</strong>
                                            <small v-if="recursive" class="clip">{{ asset.folderPath || '根目录' }}</small>
                                        </span>
                                        <Icon v-if="picking && !multiple && selection?.includes(asset.id)" name="check" :size="18" />
                                    </button>
                                </div>
                            </th>
                            <td class="asset-dimensions">
                                {{ asset.width }} × {{ asset.height }}
                                <small v-if="asset.versionIds?.length || asset.learnedMask || asset.manualMask?.includes('0')"
                                    class="asset-reference">
                                    {{ [asset.versionIds?.length ? (asset.versionIds.length + 1) + ' 个外观' : '',
                                        asset.learnedMask || asset.manualMask?.includes('0') ? '有蒙版' : ''].filter(Boolean).join(' · ') }}
                                </small>
                            </td>
                            <td>
                                <span class="asset-status" :class="asset.calibrated ? 'ready' : 'pending'">
                                    <span class="status-dot" :class="asset.calibrated ? 'good' : 'warning'" />
                                    {{ asset.calibrated ? (asset.importedAt ? '来自任务包' : '已验证') : '待校准' }}
                                </span>
                                <small v-if="!picking && asset.calibrated && asset.referenceWidth && asset.referenceHeight"
                                    class="asset-reference">
                                    参考尺寸 {{ Math.round(asset.referenceWidth) }} × {{ Math.round(asset.referenceHeight) }}
                                </small>
                            </td>
                            <td v-if="!picking" class="row-actions">
                                <slot name="actions" :asset="asset" />
                            </td>
                        </tr>
                    </tbody>
                </table>
                <div v-else class="library-empty" role="status">
                    <Icon :name="emptyFilter ? 'search' : 'image'" :size="26" />
                    <div>
                        <strong>{{ emptyFilter ? '没有找到匹配素材' : '当前目录没有素材' }}</strong>
                        <p v-if="emptyFilter">
                            <button type="button" class="text-link" @click="navigate(current.path)">清除筛选</button>
                        </p>
                        <p v-else-if="current.total">
                            <button type="button" class="text-link" @click="flat = true">
                                查看子目录中的 {{ current.total }} 张素材
                            </button>
                        </p>
                        <p v-else-if="picking">请先在素材库导入并验证所需的图片。</p>
                        <p v-else>添加文件夹可保留原有层级，也可以导入图片或从屏幕截取。</p>
                    </div>
                </div>
            </div>
        </div>
    </section>
</template>

<style scoped>
.asset-browser {
    display: grid;
    grid-template-columns: clamp(188px, 17vw, 264px) minmax(0, 1fr);
    height: max(340px, calc(100vh - 280px));
}
.picking {
    grid-template-columns: 202px minmax(0, 1fr);
    height: clamp(290px, 58vh, 570px);
}
.folder-sidebar, .folder-main {
    display: flex;
    flex-direction: column;
    min-height: 0;
    min-width: 0;
}
.folder-sidebar {
    background: var(--app-tint);
    border-right: 1px solid var(--app-border);
}
.folder-heading, .folder-toolbar, .new-folder, .tree-row, .crumbs, .asset-entry {
    display: flex;
    align-items: center;
    gap: 8px;
}
.folder-heading, .folder-toolbar {
    justify-content: space-between;
    padding: 10px 14px;
}
.folder-heading {
    min-height: 54px;
    padding-inline: 18px 14px;
    border-bottom: 1px solid var(--app-divider);
}
.new-folder, .crumbs {
    gap: 3px;
    font-size: 13px;
}
.folder-sidebar :deep(.el-tree) {
    padding: 8px;
    background: transparent;
    overflow: auto;
    color: var(--app-ink);
    --el-tree-node-content-height: 35px;
}
.folder-sidebar :deep(.el-tree-node__content) {
    border-radius: 6px;
    min-width: max-content;
}
.folder-sidebar :deep(.el-tree-node.is-current > .el-tree-node__content) {
    background: var(--app-accent-soft);
    color: var(--app-accent);
    font-weight: 600;
}
.tree-row {
    flex: 1;
    min-width: 95px;
    padding-right: 10px;
    font-size: 13px;
}
.tree-row .clip {
    max-width: 138px;
}
.tree-row small, .tree-row .asset-delete {
    margin-left: auto;
}
.tree-row small {
    color: var(--app-muted);
    font-variant-numeric: tabular-nums;
}
.clip, .entry-text strong {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
}
.crumbs {
    min-width: 0;
    flex-wrap: wrap;
    color: var(--app-muted);
    max-height: 85px;
    overflow: auto;
}
.crumbs button {
    border: 0;
    background: transparent;
    padding: 4px;
    border-radius: 5px;
    color: var(--app-muted);
    max-width: 170px;
}
.crumbs button[aria-current] {
    color: var(--app-ink);
    font-weight: 650;
}
.crumbs button:hover:not(:disabled) {
    color: var(--app-accent);
    background: var(--app-accent-soft);
}
.up {
    transform: rotate(-90deg);
}
.up:disabled {
    opacity: .4;
}
.filters {
    padding-top: 0;
}
.filters .el-checkbox {
    margin: 0;
}
.folder-list {
    flex: 1;
    min-height: 0;
    overflow: auto;
    border-top: 1px solid var(--app-divider);
}
.library-table thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--app-canvas);
}
.asset-col-status {
    width: 165px;
}
.asset-col-actions {
    width: 126px;
}
.picking .asset-col-status {
    width: 115px;
}
.picking .asset-col-dimensions {
    width: 122px;
}
.row-actions {
    white-space: nowrap;
}
.picking tbody tr {
    cursor: pointer;
}
.asset-entry .el-checkbox {
    margin: 0;
}
.asset-identity, .entry-text {
    min-width: 0;
}
.asset-thumbnail {
    display: flex;
}
.entry-text {
    display: flex;
    flex-direction: column;
    gap: 3px;
}
.entry-text small {
    font-size: 12px;
    color: var(--app-muted);
    font-weight: 400;
}
.picking tbody tr.chosen {
    background: var(--app-accent-soft);
}
.chosen .asset-identity {
    color: var(--app-accent);
}
.library-empty {
    height: 75%;
    padding-inline: 30px;
}
@media (max-width: 1230px) {
    .asset-col-dimensions {
        width: 115px;
    }
    .asset-col-status {
        width: 140px;
    }
    .asset-col-actions {
        width: 116px;
    }
    .library-table :is(th, td) {
        padding-inline: 8px;
    }
}
</style>
