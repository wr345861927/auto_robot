<script setup lang="ts">
import { inject } from 'vue';
import type { AssetDefinition } from '../../types';
import Icon from '../Icon.vue';

defineProps<{ item: AssetDefinition; size: number; width: number }>();
const images = inject<() => Record<string, string>>('verificationImages', () => ({}));
</script>
<template>
    <img v-if="images()[item.id]" :src="images()[item.id]" :alt="item.name"
        :width="width" :height="size" style="object-fit: contain" />
    <Icon v-else name="image" :size="16" />
</template>
