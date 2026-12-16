<script setup lang="ts">
import { computed } from 'vue';
import { buildFolderTree, type AssetFolder } from '../assetLibrary';
import { useAppStore } from '../store';

const path = defineModel<string>({ required: true });
const app = useAppStore();
const folders = computed(() => [buildFolderTree(app.assetFolders, []).get('')!]);
function folderTitle(node: AssetFolder): string {
    return node.path || node.name;
}
const selection = computed({
    get: () => path.value || '/',
    set: (key: string) => {
        path.value = key === '/' ? '' : key;
    },
});
</script>

<template>
    <el-tree-select
        v-model="selection"
        :data="folders"
        :props="{ label: folderTitle }"
        node-key="key"
        :default-expanded-keys="['/']"
        check-strictly
        filterable
        :render-after-expand="false"
        aria-label="素材保存目录"
    >
        <template #default="{ data }">
            <span :title="data.path || data.name">{{ data.name }}</span>
        </template>
    </el-tree-select>
</template>
