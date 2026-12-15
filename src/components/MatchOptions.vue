<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { matchModes, parseScales, type MatchMode } from '../matching';

const props = defineProps<{ allowLegacy?: boolean }>();
const mode = defineModel<MatchMode>('mode', { required: true });
const scales = defineModel<number[]>('scales', { required: true });
const draft = ref('');
const choices = computed(() => Object.entries(matchModes).filter(([key]) => props.allowLegacy || key !== 'legacy'));
const manual = computed(() => mode.value === 'manual' || mode.value === 'legacy');
const help = computed(() => {
    switch (mode.value) {
        case 'original':
            return '仅按素材原图的像素尺寸查找';
        case 'manual':
            return '按原图倍率查找，用逗号分隔';
        case 'feature':
            return '适合纹理丰富的建筑，仍需通过原图评分';
        case 'legacy':
            return '按参考分辨率换算，保留旧任务行为';
        default:
            return '自动换算分辨率，必要时搜索 0.4–2.5 倍';
    }
});

watch(scales, (values) => {
    if (values?.join(',') !== parseScales(draft.value).join(',')) {
        draft.value = (values ?? [1]).join(', ');
    }
}, { immediate: true });

function setMode(value: MatchMode) {
    mode.value = value;
    if ((value !== 'manual' && value !== 'legacy') || !scales.value?.length) {
        scales.value = [1];
    }
}
function setScales(value: string) {
    draft.value = value;
    scales.value = parseScales(value);
}
</script>
<template>
    <div class="match-options">
        <div class="match-head">
            <label>匹配模式</label>
            <span>{{ help }}</span>
        </div>
        <div class="match-inputs">
            <el-select :model-value="mode" aria-label="匹配模式" @update:model-value="setMode">
                <el-option v-for="[value, name] in choices" :key="value" :label="name" :value="value" />
            </el-select>
            <el-input v-if="manual" :model-value="draft" aria-label="指定倍率" placeholder="0.75, 1, 1.55"
                @update:model-value="setScales" />
        </div>
        <span v-if="manual && !scales?.length" class="match-invalid" role="alert">请输入 1 至 32 个倍率，每个倍率在 0.1 至 5 之间。</span>
    </div>
</template>
<style scoped>
.match-options {
    display: grid;
    gap: 7px;
    margin-bottom: 14px;
    width: 100%;
}
.match-head, .match-inputs {
    display: flex;
    align-items: center;
    gap: 8px;
}
.match-head {
    justify-content: space-between;
    flex-wrap: wrap;
    row-gap: 2px;
    line-height: 1.5;
}
.match-head label {
    font-weight: 600;
    font-size: 13px;
}
.match-head span {
    font-size: 12px;
    color: var(--app-muted);
}
.match-inputs .el-select, .match-inputs .el-input {
    flex: 1;
    min-width: 0;
}
.match-invalid {
    font-size: 12px;
    color: var(--el-color-danger);
}
</style>
