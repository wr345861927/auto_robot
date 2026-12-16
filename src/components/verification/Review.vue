<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue';
import { classify, scoreOf, stamp, status, type Row } from './session';
import { scaleLabel } from '../../matching';
import { ipc } from '../../store';
import Icon from '../Icon.vue';
import Scene from './Scene.vue';
import AssetImage from '../AssetImage.vue';
import { assetLabel, assetMatches } from '../../assetLibrary';

const props = defineProps<{
    rows: Row[];
    summary: string;
    optimization: string;
    round: number;
}>();
const emit = defineEmits<{ zoom: [scene: string, row: Row]; supplement: [rows: Row[]] }>();
const search = ref('');
const current = ref('all');
const category = { check: 0, miss: 1, hit: 2 };
const items = props.rows.slice().sort((a, b) => category[classify(a)] - category[classify(b)]);
const tabs = computed(() => [
    { key: 'all', text: '全部', total: props.rows.length },
    { key: 'hit', text: '可保存' },
    { key: 'check', text: '需复核' },
    { key: 'miss', text: props.rows.some(row => row.error) ? '未找到或异常' : '未找到' }
].map(tab => ({ ...tab, total: tab.total ?? props.rows.filter(r => classify(r) === tab.key).length })));
const shown = computed(() => items.filter(row =>
    (current.value === 'all' || classify(row) === current.value) && assetMatches(row, search.value)
));
const bulk = computed(() => shown.value.filter(row => classify(row) === 'hit'));
const bulkChecked = computed(() => bulk.value.filter(row => row.chosen).length);
const selected = ref(items[0]?.id);
const active = computed(() => shown.value.find(r => r.id === selected.value) || shown.value[0]);
const index = computed(() => shown.value.indexOf(active.value));
const list = ref<HTMLElement>();
const found = computed(() => active.value && classify(active.value) !== 'miss');
const scene = ref('');
const failure = ref('');
const position = computed(() => active.value?.boxes[0]);
const box = computed(() => {
    const rect = position.value;
    return rect ? '(' + rect.x + ', ' + rect.y + ') · ' + rect.width + ' × ' + rect.height : '';
});
watch(active, async (row, _, onCleanup) => {
    scene.value = '';
    failure.value = '';
    if (!row?.boxes.length) {
        return;
    }
    let stale = false;
    onCleanup(() => {
        stale = true;
    });
    try {
        const result = await ipc<string>('verification_evidence', { id: row.passId, asset: row.id });
        if (!stale) {
            scene.value = result;
        }
    } catch (error) {
        if (!stale) {
            failure.value = String(error);
        }
    }
}, { immediate: true });
const description = computed(() => {
    const row = active.value;
    if (!row) {
        return '';
    }
    if (row.error) {
        return row.error;
    }
    if (!found.value) {
        if (row.score) {
            if (row.videoName) {
                return '最佳分数低于 85%。可换用更清晰的全屏录制，或在设备上打开目标页面补采。';
            }
            return '最佳分数低于 85%。请在目标页面多停留一会儿，或在匹配设置中涂抹需要忽略的位置。';
        }
        return '本次画面中未发现这个素材。可以换一段录屏，或在设备上打开对应页面后单独补采。';
    }
    if (row.skipped) {
        return '本轮将跳过该素材，保存和批量补采都不包含此项。可取消跳过。';
    }
    if (row.other) {
        return '画面中有多个相似位置，不能确定唯一目标。请换到只出现一次的页面补采，或截取更有区分度的素材。';
    }
    if (row.reviewed) {
        return '已人工确认。保存后会将该素材标记为已校准。';
    }
    if (row.detail.requiresReview) {
        return '综合匹配需要人工复核。确认是同一目标后，任务才能使用该素材的分块匹配结果。';
    }
    if (row.phase === 'check') {
        return '分数未达到 95%。请核对原素材与框选位置，确认是同一个目标再加入勾选。';
    }
    return '原图匹配分数达到 95% 且位置唯一。首次可靠命中后已停止查找。';
});

function select(id: string) {
    selected.value = id;
    nextTick(() => {
        list.value?.querySelector('[aria-current="true"]')?.scrollIntoView({ block: 'nearest' });
    });
}
function next(offset: number) {
    const row = shown.value[index.value + offset];
    if (row) {
        select(row.id);
    }
}
function toggleAll(value: boolean | string | number) {
    for (const row of bulk.value) {
        row.chosen = value === true;
    }
}
function confirm(row: Row, value: boolean) {
    const before = current.value;
    row.reviewed = value;
    row.skipped = false;
    row.chosen = value;
    if (before !== 'all' && !shown.value.length) {
        current.value = 'all';
        nextTick(() => select(row.id));
    }
}
function skip(row: Row) {
    row.skipped = !row.skipped;
    if (row.skipped) {
        const nextItem = shown.value.find(r => classify(r) === 'check' && !r.skipped);
        if (nextItem) {
            select(nextItem.id);
        }
    }
}
watch([search, current], () => {
    selected.value = shown.value[0]?.id;
    if (list.value) {
        list.value.scrollTop = 0;
    }
});
</script>
<template>
    <div class="report">
        <div class="report-heading">
            <div class="compact-tabs" role="group" aria-label="按验证结果筛选">
                <button v-for="tab in tabs" :key="tab.key" type="button"
                    :aria-pressed="current === tab.key" @click="current = tab.key">
                    <span v-if="tab.key !== 'all'" class="status-dot" :class="tab.key"></span>
                    {{ tab.text }} {{ tab.total }}
                </button>
            </div>
            <div class="report-info">
                <div>{{ round > 1 ? '第 ' + round + ' 轮 · ' : '' }}{{ summary }}</div>
                <div v-if="optimization" :title="optimization">{{ optimization }}</div>
            </div>
        </div>
        <div class="report-main" @keydown.up.prevent="next(-1)" @keydown.down.prevent="next(1)">
            <div class="report-left">
                <div class="row-picker">
                    <el-checkbox v-if="bulk.length" :model-value="bulkChecked === bulk.length"
                        :indeterminate="bulkChecked > 0 && bulkChecked < bulk.length" @change="toggleAll">
                        全选可保存项
                    </el-checkbox>
                    <span v-else class="sub">逐项查看</span>
                    <el-input v-model="search" aria-label="搜索验证结果" placeholder="搜索素材" clearable
                        @keydown.up.stop @keydown.down.stop>
                        <template #prefix><Icon name="search" :size="15" /></template>
                    </el-input>
                </div>
                <div class="result-list" ref="list" aria-label="本轮结果">
                    <div class="result-row" v-for="row in shown" :key="row.id" :class="{ active: active === row }">
                        <el-checkbox v-if="classify(row) === 'hit'" v-model="row.chosen" :aria-label="'勾选保存' + assetLabel(row)" />
                        <span v-else class="row-icon" :class="classify(row)">
                            <Icon :name="row.skipped ? 'close' : row.phase === 'check' ? 'info' : 'search'" :size="15" />
                        </span>
                        <button class="result-select" type="button" :aria-current="active === row ? 'true' : 'false'" @click="select(row.id)">
                            <span class="crop-holder" aria-hidden="true"><AssetImage :item="row" :size="29" :width="34" /></span>
                            <span class="item-name" :title="assetLabel(row)">{{ assetLabel(row) }}</span>
                            <span class="score">{{ scoreOf(row) }}</span>
                            <span class="pill" :class="row.skipped ? 'miss' : classify(row)">{{ status(row) }}</span>
                        </button>
                    </div>
                    <div v-if="!shown.length" class="none">没有符合条件的素材</div>
                </div>
            </div>

            <div v-if="active" class="report-right">
                <div class="detail-header">
                    <h3 :title="assetLabel(active)">{{ assetLabel(active) }}</h3>
                    <span class="pill" :class="active.skipped ? 'miss' : classify(active)">{{ status(active) }}</span>
                    <div class="page-controls">
                        <button class="close-button back" aria-label="上一个素材" :disabled="index === 0" @click="next(-1)"><Icon name="chevron" :size="15" /></button>
                        <span>{{ index + 1 }} / {{ shown.length }}</span>
                        <button class="close-button" aria-label="下一个素材" :disabled="index === shown.length - 1" @click="next(1)"><Icon name="chevron" :size="15" /></button>
                    </div>
                </div>

                <div class="evidence" v-if="found">
                    <div class="evidence-frame">
                        <div v-if="!scene" class="none">{{ failure || '正在读取匹配画面…' }}</div>
                        <Scene v-else :scene="scene" :row="active" @zoom="emit('zoom', scene, active)" />
                        <button v-if="scene" class="zoom-link" type="button" @click="emit('zoom', scene, active)">
                            <Icon name="eye" :size="14" />放大画面
                        </button>
                    </div>
                    <div class="facts">
                        <div class="compare">
                            <div>
                                <div class="swatch"><AssetImage :item="active" :size="62" :width="92" /></div>
                                <span>原图 {{ active.width }} × {{ active.height }}</span>
                            </div>
                            <Icon name="arrow" :size="15" />
                            <div>
                                <div class="swatch">
                                    <svg v-if="scene && position" width="98" height="72" overflow="hidden"
                                        :viewBox="[position.x, position.y, position.width, position.height].join(' ')">
                                        <image :href="scene" :width="active.frameWidth" :height="active.frameHeight" />
                                        <rect v-bind="position" stroke="#30c28c" vector-effect="non-scaling-stroke" fill="none" />
                                    </svg>
                                </div>
                                <span v-if="position">命中 {{ position.width }} × {{ position.height }}</span>
                            </div>
                        </div>
                        <dl class="meta">
                            <div><dt>{{ active.detail.requiresReview ? '综合分数' : '原图分数' }}</dt><dd class="value" :class="classify(active)">{{ scoreOf(active) }}</dd></div>
                            <div v-if="active.detail.support">
                                <dt>原图 / 分块</dt>
                                <dd>{{ ((active.detail.pixelScore ?? 0) * 100).toFixed(1) }}% · {{ active.detail.support }}/16 块</dd>
                            </div>
                            <div><dt>匹配方式</dt><dd>{{ scaleLabel(active.detail) }}</dd></div>
                            <div v-if="active.detail.inliers"><dt>特征定位</dt><dd>{{ active.detail.inliers }} 个一致点</dd></div>
                            <div v-if="active.videoName"><dt>录屏文件</dt><dd class="video-name" :title="active.videoName">{{ active.videoName }}</dd></div>
                            <div><dt>命中画面</dt><dd>{{ round > 1 ? '第 ' + active.round + ' 轮 · ' : '' }}{{ stamp(active.time, !!active.videoName) }}{{ active.dense ? ' · 补扫' : '' }}</dd></div>
                            <div><dt>{{ active.videoName ? '视频坐标' : '设备坐标' }}</dt><dd>{{ active.other ? active.boxes.length + (active.boxes.length === 8 ? '+' : '') + ' 处相似位置' : box }}</dd></div>
                        </dl>
                        <el-checkbox v-if="active.detail.learnedMask && !active.other" v-model="active.learn">
                            保存动态蒙版 · {{ active.detail.sampleCount }} 帧 · {{ active.detail.dynamicCells }} 格变化
                        </el-checkbox>
                        <div class="decision" :class="classify(active)"><p>{{ description }}</p></div>
                        <div class="decision-actions">
                            <template v-if="classify(active) === 'check'">
                                <el-button @click="skip(active)">{{ active.skipped ? '取消跳过' : '跳过' }}</el-button>
                                <el-button v-if="active.skipped || active.other" plain type="primary" @click="emit('supplement', [active])">单独补采</el-button>
                                <el-button v-else type="primary" plain :disabled="!scene" @click="confirm(active, true)">确认并勾选</el-button>
                            </template>
                            <template v-else>
                                <el-button v-if="active.reviewed" link @click="confirm(active, false)">撤销复核</el-button>
                                <el-checkbox v-model="active.chosen" aria-label="保存当前素材">加入本次保存</el-checkbox>
                            </template>
                        </div>
                    </div>
                </div>

                <div v-else class="missing-detail">
                    <div class="swatch"><AssetImage :item="active" :size="84" :width="144" /></div>
                    <h3>{{ active.error ? '无法验证' : active.score ? '最佳分数 ' + scoreOf(active) : '本次未找到' }}</h3>
                    <p v-if="scaleLabel(active.detail)">最佳候选 · {{ scaleLabel(active.detail) }}</p>
                    <p>{{ description }}</p>
                    <el-button plain type="primary" @click="emit('supplement', [active])"><Icon name="refresh" :size="15" />单独补采</el-button>
                </div>
            </div>
            <div v-else class="none">切换筛选条件查看其他结果</div>
        </div>
    </div>
</template>
