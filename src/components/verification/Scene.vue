<script setup lang="ts">
import type { Row } from './session';

defineProps<{
    scene: string;
    row?: Row;
    expanded?: boolean;
    offline?: boolean;
}>();
const emit = defineEmits<{ zoom: [] }>();
</script>
<template>
    <button type="button" class="scene" :class="{ offline, expanded }"
        :aria-label="expanded ? '收起大图' : '放大设备画面'" @click="emit('zoom')">
        <svg v-if="row" :viewBox="'0 0 ' + row.frameWidth + ' ' + row.frameHeight"
            width="100%" height="100%" preserveAspectRatio="xMidYMid meet" aria-label="匹配位置">
            <image :href="scene" :width="row.frameWidth" :height="row.frameHeight" />
            <g v-for="(box, index) in row.boxes" :key="index" fill="none">
                <rect v-bind="box" stroke="#16332e" stroke-width="5" vector-effect="non-scaling-stroke" />
                <rect v-bind="box" :stroke="row.phase === 'check' && !row.reviewed ? '#ffbe38' : '#30f7b9'"
                    stroke-width="2.5" vector-effect="non-scaling-stroke" />
            </g>
        </svg>
        <img v-else :src="scene" alt="设备画面" draggable="false" />
    </button>
</template>
