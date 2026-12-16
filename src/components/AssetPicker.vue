<script setup lang="ts">
import { computed, ref } from 'vue';
import { ElMessage } from 'element-plus';
import { assetLabel } from '../assetLibrary';
import { useAppStore } from '../store';
import type { AssetDefinition } from '../types';
import AssetBrowser from './AssetBrowser.vue';
import Icon from './Icon.vue';

const model = defineModel<string | string[]>({ required: true });
const props = defineProps<{
    title: string;
    multiple?: boolean;
    limit?: number;
    candidates?: AssetDefinition[];
}>();
const app = useAppStore();
const visible = ref(false);
const folderPath = ref('');
const selected = ref<string[]>([]);
const lookup = computed(() => new Map(app.assets.map(asset => [asset.id, asset])));
const committed = computed(() => Array.isArray(model.value) ? model.value : model.value ? [model.value] : []);

function describe(id: string): string {
    const asset = lookup.value.get(id);
    if (!asset) {
        return '已移除的素材';
    }
    return assetLabel(asset) + (asset.calibrated ? '' : ' · 待校准');
}
function openPicker(): void {
    selected.value = [...committed.value];
    folderPath.value = lookup.value.get(selected.value[0])?.folderPath ?? '';
    visible.value = true;
}
function deselect(id: string): void {
    selected.value = selected.value.filter(key => key !== id);
}
function choose(asset: AssetDefinition): void {
    if (!props.multiple) {
        selected.value = [asset.id];
    } else if (selected.value.includes(asset.id)) {
        deselect(asset.id);
    } else if (props.limit && selected.value.length >= props.limit) {
        ElMessage.warning('最多选择 ' + props.limit + ' 个素材');
    } else {
        selected.value.push(asset.id);
    }
}
function confirm(): void {
    if (props.multiple) {
        model.value = [...selected.value];
    } else if (model.value !== selected.value[0]) {
        // 重选同一锚点不应清除已记录的参考框。
        model.value = selected.value[0];
    }
    visible.value = false;
}
</script>

<template>
    <button class="picker-trigger" type="button" aria-haspopup="dialog" :aria-label="title"
        :title="committed.map(describe).join('\n') || title" @click="openPicker">
        <Icon name="folder" :size="16" />
        <span :class="{ placeholder: !committed.length }">{{ committed.length ? describe(committed[0]) : title }}</span>
        <b v-if="committed.length > 1">共 {{ committed.length }} 张</b>
        <Icon name="chevron" :size="13" />
    </button>
    <el-dialog v-model="visible" :title="title" width="880px" append-to-body align-center destroy-on-close
        :close-on-click-modal="false">
        <AssetBrowser v-model:folder-path="folderPath" :assets="candidates ?? app.assets"
            :selection="selected" :multiple="multiple" @choose="choose" />
        <div class="picked">
            <span>已选 {{ selected.length }}{{ limit ? ' / ' + limit : '' }} 张</span>
            <div class="picked-items">
                <el-tag v-for="id in selected" :key="id" :title="describe(id)" :closable="multiple"
                    @close="deselect(id)">
                    <span>{{ describe(id) }}</span>
                </el-tag>
            </div>
            <el-button v-if="multiple && selected.length" link @click="selected = []">清空</el-button>
        </div>
        <template #footer>
            <el-button @click="visible = false">取消</el-button>
            <el-button type="primary" :disabled="!multiple && !selected.length" @click="confirm">确认选择</el-button>
        </template>
    </el-dialog>
</template>

<style scoped>
.picker-trigger, .picked, .picked-items {
    display: flex;
    align-items: center;
    gap: 8px;
    min-width: 0;
    color: var(--app-muted);
    font-size: 13px;
}
.picker-trigger {
    width: 100%;
    min-height: 32px;
    border: 1px solid var(--el-border-color);
    border-radius: var(--el-border-radius-base);
    background: #fff;
    text-align: left;
    padding: 5px 9px;
}
.picker-trigger:hover {
    border-color: var(--app-accent);
}
.picker-trigger span, .picked-items span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
}
.picker-trigger span {
    flex: 1;
}
.picker-trigger b {
    color: var(--app-accent);
    font-weight: 500;
}
.placeholder {
    color: var(--el-text-color-placeholder);
}
.picked {
    padding-top: 12px;
    min-height: 40px;
    white-space: nowrap;
}
.picked-items {
    flex: 1;
    overflow-x: auto;
    padding-bottom: 2px;
}
.picked-items .el-tag {
    flex-shrink: 0;
}
.picked-items .el-tag span {
    display: block;
    max-width: 300px;
}
</style>
