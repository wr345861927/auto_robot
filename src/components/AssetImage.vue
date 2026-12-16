<script setup lang="ts">
import { onMounted, onUnmounted, ref, watch } from 'vue';
import { ipc, native } from '../store';
import Icon from './Icon.vue';

const props = defineProps<{
    item: { id: string; name: string };
    size?: number;
    width?: number;
}>();
const holder = ref<HTMLElement>();
const visible = ref(false);
const image = ref('');
const error = ref('');
let observer: IntersectionObserver | undefined;

onMounted(() => {
    if (!native || !holder.value) {
        return;
    }
    observer = new IntersectionObserver(([entry]) => {
        if (entry.isIntersecting) {
            visible.value = true;
            observer?.disconnect();
        }
    }, { rootMargin: '120px' });
    observer.observe(holder.value);
});
onUnmounted(() => observer?.disconnect());
watch([visible, () => props.item.id], async ([shown, id], _, onCleanup) => {
    image.value = '';
    error.value = '';
    if (!shown) {
        return;
    }
    let current = true;
    onCleanup(() => {
        current = false;
    });
    try {
        const url = await ipc<string>('asset_image', { id, thumbnail: true });
        if (current) {
            image.value = url;
        }
    } catch (reason) {
        if (current) {
            error.value = String(reason);
        }
    }
});
</script>
<template>
    <span ref="holder" class="asset-image" :title="error || undefined"
        :style="{ width: width && width + 'px', height: size && size + 'px' }">
        <img v-if="image" :src="image" :alt="item.name" />
        <Icon v-else :name="error ? 'info' : 'image'" :size="16" />
    </span>
</template>
<style scoped>
.asset-image {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    flex-shrink: 0;
    min-width: 0;
    min-height: 0;
    width: 100%;
    height: 100%;
}
img {
    height: 100%;
    width: 100%;
    object-fit: contain;
}
</style>
