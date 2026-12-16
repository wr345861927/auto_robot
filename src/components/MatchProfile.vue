<script setup lang="ts">
import { computed, ref } from 'vue';
import { ElMessage } from 'element-plus';
import { attempt, ipc, useAppStore } from '../store';
import { assetLabel } from '../assetLibrary';
import AssetPicker from './AssetPicker.vue';
import AssetImage from './AssetImage.vue';
import { scaleLabel } from '../matching';
import type { AssetDefinition } from '../types';
import Icon from './Icon.vue';

const props = defineProps<{ asset: AssetDefinition }>();
const emit = defineEmits<{ close: [] }>();
const app = useAppStore();
const asset = props.asset;
const image = ref<string>();
void attempt(() => ipc<string>('asset_image', { id: asset.id })).then(url => {
    image.value = url ?? '';
});
const empty = '-'.repeat(256);
const manual = ref(asset.manualMask || empty);
const clearLearned = ref(false);
const recalibrate = ref(false);
const tool = ref<'0' | '4' | '-'>('0');
const versions = ref([...(asset.versionIds ?? [])]);
const versionItems = computed(() => versions.value.map(id => ({
    id,
    asset: app.assets.find(item => item.id === id),
})));
const undo = ref<string[]>([]);
const saving = ref(false);
const original = asset.learnedMask || '4'.repeat(256);
const mask = computed(() => manual.value.split('').map((entry, index) => {
    if (entry !== '-') {
        return Number(entry);
    }
    return clearLearned.value ? 4 : Number(original[index]);
}));
const retained = computed(() => mask.value.reduce((total, weight) => total + weight, 0) / 1024);
const changed = computed(() => mask.value.some((value, i) => {
    const initial = asset.manualMask?.[i] ?? '-';
    return value !== Number(initial === '-' ? original[i] : initial);
}));
const candidates = computed(() => app.assets.filter(item => item.id !== asset.id && item.calibrated && !item.versionIds?.length));
const owner = computed(() => app.assets.find(item => item.versionIds?.includes(asset.id)));
const stageStyle = computed(() => ({
    aspectRatio: asset.width + ' / ' + asset.height,
    width: 'min(100%, ' + Math.max(1, 280 * asset.width / asset.height) + 'px)',
}));
let last: [number, number] | undefined;

function snapshot() {
    undo.value = [...undo.value.slice(-24), manual.value];
}
function draw(event: PointerEvent) {
    const canvas = event.currentTarget as HTMLElement;
    if (event.type === 'pointerdown') {
        if (event.button !== 0) {
            return;
        }
        snapshot();
        canvas.setPointerCapture(event.pointerId);
    }
    if (!canvas.hasPointerCapture(event.pointerId)) {
        return;
    }
    const rect = canvas.getBoundingClientRect();
    const x = Math.floor((event.clientX - rect.left) * 16 / rect.width);
    const y = Math.floor((event.clientY - rect.top) * 16 / rect.height);
    if (x < 0 || y < 0 || x > 15 || y > 15) {
        last = undefined;
        return;
    }
    const [px, py] = last ?? [x, y];
    const steps = Math.max(1, Math.abs(x - px), Math.abs(y - py));
    const next = manual.value.split('');
    for (let i = 1; i <= steps; i++) {
        const col = Math.round(px + (x - px) * i / steps);
        const row = Math.round(py + (y - py) * i / steps);
        next[row * 16 + col] = tool.value;
    }
    last = [x, y];
    manual.value = next.join('');
}
function reset() {
    snapshot();
    manual.value = empty;
}
function revert() {
    manual.value = undo.value.pop() ?? manual.value;
}
async function save() {
    if (saving.value || retained.value < 0.5) {
        return;
    }
    saving.value = true;
    try {
        await ipc('save_match_profile', {
            id: asset.id,
            profile: {
                revision: asset.profileRevision, verifiedAt: asset.verifiedAt,
                versionIds: versions.value, manualMask: manual.value,
                clearLearned: clearLearned.value, recalibrate: recalibrate.value,
            },
        });
        await app.refresh();
        ElMessage.success(changed.value || recalibrate.value ? '已保存，请重新验证素材' : '已保存匹配设置');
        emit('close');
    } catch (error) {
        ElMessage.error(String(error));
    } finally {
        saving.value = false;
    }
}
</script>

<template>
    <el-dialog :model-value="true" title="匹配设置" width="820px" align-center append-to-body
        :close-on-click-modal="false" @close="emit('close')">
        <div class="profile-grid">
            <section>
                <div class="profile-title">
                    <strong :title="assetLabel(asset)">{{ assetLabel(asset) }}</strong>
                    <small>{{ asset.width }} × {{ asset.height }}</small>
                </div>
                <div class="mask-stage">
                    <div v-if="image" class="mask-canvas" :style="stageStyle"
                        @pointerdown.prevent="draw" @pointermove="draw" @lostpointercapture="last = undefined"
                        @pointercancel="last = undefined" @pointerup="last = undefined">
                        <img :src="image" :alt="asset.name" draggable="false" />
                        <span v-for="(weight, i) in mask" :key="i"
                            :class="{ ignored: manual[i] === '0', restored: manual[i] === '4' }"
                            :style="weight < 4 && manual[i] === '-' ? { background: 'rgba(226, 145, 32, ' + (4 - weight) * 0.18 + ')' } : {}">
                        </span>
                    </div>
                    <small v-else>{{ image === undefined ? '正在加载素材…' : '素材加载失败' }}</small>
                </div>
                <div class="mask-tools">
                    <el-radio-group v-model="tool" size="small" aria-label="蒙版画笔">
                        <el-radio-button value="0">忽略</el-radio-button>
                        <el-radio-button value="4">保留</el-radio-button>
                        <el-radio-button value="-">跟随学习</el-radio-button>
                    </el-radio-group>
                    <el-button link :disabled="!undo.length" @click="revert">撤销</el-button>
                    <el-button link @click="reset">清空手绘</el-button>
                </div>
                <p>在图上拖动涂抹。红色区域忽略，绿色区域保留，橙色表示从多帧画面学到的变化。</p>
                <p :class="{ invalid: retained < 0.5 }">有效权重 {{ (retained * 100).toFixed(1) }}% · 至少保留 50%</p>
                <el-checkbox v-if="asset.learnedMask" v-model="clearLearned">清除自动蒙版（来自 {{ asset.sampleCount }} 帧）</el-checkbox>
            </section>
            <section class="profile-side">
                <div class="profile-title"><strong>其他外观版本</strong><small>{{ versions.length }} / 5</small></div>
                <p v-if="owner">此素材已关联到「{{ assetLabel(owner) }}」，请在主素材中管理外观。</p>
                <template v-else>
                    <p>选择已校准的同一目标，例如升级后的建筑。任务会同时查找这些外观，命中后仍返回主素材。</p>
                    <AssetPicker v-model="versions" multiple :limit="5" :candidates="candidates" title="选择已校准的其他外观" />
                    <div class="version-list">
                        <div v-for="{ id, asset: version } in versionItems" :key="id">
                            <AssetImage v-if="version" :item="version" :width="34" :size="34" />
                            <span :title="version && assetLabel(version)">{{ version ? assetLabel(version) : '已移除的素材' }}</span>
                            <button type="button" aria-label="移除关联" @click="versions = versions.filter(key => key !== id)">
                                <Icon name="close" :size="14" />
                            </button>
                        </div>
                    </div>
                </template>
                <div class="profile-title"><strong>最近验证</strong><small>{{ asset.stableVerified ? '分块匹配已复核' : '原图优先' }}</small></div>
                <div v-if="asset.matchHistory?.length" class="history">
                    <div v-for="item in asset.matchHistory" :key="item.at">
                        <span>{{ scaleLabel(item) }} · {{ item.reviewed ? '已复核' : '原图' }}</span>
                        <b>{{ (item.score * 100).toFixed(1) }}%</b>
                        <small>{{ new Date(item.at).toLocaleString() }}{{ item.support ? ' · ' + item.support + '/16 块' : '' }}</small>
                    </div>
                </div>
                <p v-else>完成验证后，这里会列出最近 8 次的倍率和分数。</p>
                <el-checkbox v-if="asset.calibrated" v-model="recalibrate">重新加入待校准列表</el-checkbox>
            </section>
        </div>
        <template #footer>
            <div class="profile-footer">
                <small>{{ (changed || recalibrate) && asset.calibrated ? '保存后需要重新验证，引用此素材的任务暂时无法运行。' : '只保存匹配信息，原图保持不变。' }}</small>
                <el-button @click="emit('close')">取消</el-button>
                <el-button type="primary" :disabled="retained < 0.5" :loading="saving" @click="save">保存设置</el-button>
            </div>
        </template>
    </el-dialog>
</template>

<style scoped>
.profile-grid {
    display: grid;
    grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr);
    gap: 22px;
    max-height: 68vh;
    overflow-y: auto;
}
.profile-grid p, .profile-grid small, .profile-footer small {
    color: var(--app-muted);
    font-size: 12px;
    line-height: 1.6;
    margin: 6px 0;
}
.profile-grid .invalid {
    color: var(--el-color-danger);
}
.profile-title, .mask-tools, .version-list > div, .profile-footer {
    display: flex;
    align-items: center;
    gap: 8px;
}
.profile-title strong, .version-list span:not(.asset-image) {
    flex: 1;
    min-width: 0;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
}
.profile-side {
    border-left: 1px solid var(--app-divider);
    padding-left: 20px;
}
.mask-stage {
    display: grid;
    place-items: center;
    height: 296px;
    border-radius: 9px;
    border: 1px solid var(--app-divider);
    background: var(--app-tint);
    padding: 7px;
    margin: 6px 0 12px;
}
.mask-canvas {
    display: grid;
    position: relative;
    grid-template-columns: repeat(16, 1fr);
    grid-template-rows: repeat(16, 1fr);
    cursor: crosshair;
    touch-action: none;
    user-select: none;
}
.mask-canvas img {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    pointer-events: none;
}
.mask-canvas span {
    position: relative;
    box-shadow: inset 0 0 0 0.5px #fff3;
    pointer-events: none;
}
.ignored {
    background: #d33845ad;
}
.restored {
    background: #17aa7466;
}
.mask-tools .el-radio-group, .profile-footer small {
    margin-right: auto;
}
.version-list, .history {
    max-height: 132px;
    overflow-y: auto;
    margin: 8px 0 12px;
}
.version-list button {
    cursor: pointer;
    background: transparent;
    border: 0;
    color: var(--app-muted);
}
.history > div {
    display: grid;
    grid-template-columns: 1fr auto;
    font-size: 12px;
    padding: 6px 0;
    border-top: 1px solid var(--app-divider);
}
.history small {
    grid-column: 1 / -1;
    margin: 0;
}
</style>
