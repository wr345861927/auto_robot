<script setup lang="ts">
import { computed, onBeforeUnmount, ref, watch } from 'vue';
import { ElMessage } from 'element-plus';
import { ipc, native, useAppStore } from '../store';
import { clone, type Frame, type Rect, type TaskDefinition } from '../types';
import { nextSmartName, readLabels, smartError, type SmartBinding, type SmartCell, type SmartConfig, type SmartPreview } from '../smartOcr';
import SmartTemplates from './SmartTemplates.vue';
import Icon from './Icon.vue';

const props = defineProps<{ params: Partial<SmartConfig>; task: TaskDefinition; nodeId: string }>();
const emit = defineEmits<{ apply: [config: SmartConfig] }>();
const app = useAppStore();
const opened = ref(false);
const busy = ref(false);
const showJson = ref(false);
const message = ref('');
const frame = ref<Frame>();
const preview = ref<SmartPreview>();
const index = ref(0);
const focus = ref<Rect>();
const saved = computed<SmartConfig>(() => ({
    output: props.params.output || 'table',
    columns: props.params.columns || 0,
    bindings: props.params.bindings || [],
}));
const draft = ref<SmartConfig>(clone(saved.value));
const table = computed(() => preview.value?.tables[index.value]);
const connected = computed(() => app.connected.some((d) => d.serial === app.selectedSerial));
const badLabels = computed(() => {
    const seen = new Set<string>();
    const repeated = new Set<string>();
    for (const row of table.value?.rows || []) {
        if (seen.has(row.label)) {
            repeated.add(row.label);
        }
        seen.add(row.label);
    }
    return repeated;
});
const data = computed(() => Object.fromEntries((table.value?.rows || []).map((row) => [
    row.label,
    row.values.map((cell) => cell?.text ?? null),
])));
const error = computed(() => {
    const config = draft.value;
    const invalid = smartError(config);
    if (invalid || !preview.value) {
        return invalid;
    }
    if (!table.value || badLabels.value.size) {
        return '请使用行名唯一的表格';
    }
    if (config.columns !== table.value.columns) {
        return '列数已变化，请清空后重新选择字段';
    }
    for (const field of config.bindings) {
        const cell = cellFor(field);
        if (!cell) {
            return '未找到「' + field.label + '」的已选字段，请重新识别或移除该绑定';
        }
        if (field.read !== 'text' && typeof cell[field.read] !== 'number') {
            return '「' + field.label + '」格式有变化，请检查读取类型';
        }
    }
    if (matchingTables().length !== 1) {
        return '有多张表格符合选择，请增加能区分表格的字段';
    }
    return '';
});
let request = 0;

function matchingTables() {
    const config = draft.value;
    return (preview.value?.tables || []).filter((t) =>
        t.columns === config.columns && config.bindings.every((f) => t.rows.some((r) => r.label === f.label)),
    );
}

function clearCapture() {
    request += 1;
    busy.value = false;
    preview.value = undefined;
    frame.value = undefined;
    message.value = '';
    index.value = 0;
    focus.value = undefined;
    showJson.value = false;
}

onBeforeUnmount(clearCapture);
watch(() => app.selectedSerial, clearCapture);
watch(index, () => {
    focus.value = undefined;
    showJson.value = false;
});

async function scan() {
    if (!connected.value || busy.value) {
        return;
    }
    clearCapture();
    const token = request;
    const serial = app.selectedSerial;
    busy.value = true;
    try {
        const snapshot = await ipc<Frame>('capture_screen', { serial, fresh: true });
        if (request !== token || snapshot.serial !== serial) {
            return;
        }
        frame.value = snapshot;
        const result = await ipc<SmartPreview>('inspect_frame', {
            frameId: snapshot.id,
            kind: 'smartOcr',
            params: {},
        });
        if (request !== token) {
            return;
        }
        preview.value = result;
        const hit = matchingTables()[0];
        if (hit) {
            index.value = result.tables.indexOf(hit);
        }
        if (!result.tables.length) {
            message.value = '未找到重复的名称和数值列。请完整显示至少两行，或使用普通文字识别。';
        }
    } catch (reason) {
        if (request === token) {
            message.value = String(reason);
        }
    } finally {
        if (request === token) {
            busy.value = false;
        }
    }
}

function edit(capture: boolean) {
    clearCapture();
    draft.value = clone(saved.value);
    opened.value = true;
    if (capture) {
        void scan();
    }
}

function cellFor(field: SmartBinding) {
    return table.value?.rows.find((row) => row.label === field.label)?.values[field.column];
}

function binding(label: string, column: number) {
    return draft.value.bindings.find((field) => field.label === label && field.column === column);
}

function toggle(label: string, column: number, cell: SmartCell | null) {
    if (!table.value || !cell) {
        return;
    }
    focus.value = cell.bounds;
    const config = draft.value;
    const field = binding(label, column);
    if (field) {
        config.bindings.splice(config.bindings.indexOf(field), 1);
        return;
    }
    if (config.bindings.length && config.columns !== table.value.columns) {
        ElMessage.warning('列数已变化，请先清空已选字段');
        return;
    }
    const variable = nextSmartName(props.task, { id: props.nodeId, config });
    config.columns = table.value.columns;
    config.bindings.push({ label, column, variable, read: cell.number === null ? 'text' : 'number' });
}

function apply(config: SmartConfig) {
    emit('apply', clone({ output: config.output, columns: config.columns, bindings: config.bindings }));
    opened.value = false;
}
</script>

<template>
    <section class="smart-summary">
        <el-button type="primary" :disabled="!native" @click="edit(true)">
            <Icon name="scan" :size="16" />自动识别当前屏幕
        </el-button>
        <small v-if="!native" class="helper">请在桌面端连接设备后识别。</small>
        <template v-if="saved.bindings.length">
            <button type="button" class="smart-edit" @click="edit(false)">
                <span>已绑定 {{ saved.bindings.length }} 个字段</span>
                <strong>编辑</strong>
            </button>
            <div v-for="field in saved.bindings" :key="field.variable" class="smart-pair">
                <span>{{ field.label }} · 列 {{ field.column + 1 }} · {{ readLabels[field.read] }}</span>
                <code>{{ field.variable }}.{{ field.read === 'text' ? 'text' : 'number' }}</code>
            </div>
            <p class="helper">整表输出到 {{ saved.output }}.data。任一绑定未命中时走「未找到」。</p>
        </template>
        <p v-else class="helper">打开含名称与数值的列表，点选需要读取的单元格。</p>
        <SmartTemplates :config="saved" @apply="apply" />
    </section>
    <el-dialog v-model="opened" title="智能识别" class="smart-ocr-dialog" width="min(1100px, 94vw)"
        append-to-body destroy-on-close align-center :close-on-click-modal="false" @close="clearCapture">
        <div class="smart-toolbar">
            <el-select v-model="app.selectedSerial" placeholder="选择已连接设备" style="width: 230px">
                <el-option v-for="d in app.connected" :key="d.serial" :value="d.serial" :label="app.deviceName(d.serial)" />
            </el-select>
            <el-button :loading="busy" :disabled="!connected" @click="scan">
                <Icon name="refresh" :size="15" />{{ frame ? '重新识别' : '截图并识别' }}
            </el-button>
            <span v-if="!connected">请先连接设备</span>
            <span v-else-if="busy">{{ frame ? '正在分析行列…' : '正在获取截图…' }}</span>
            <span v-else-if="preview">{{ preview.tables.length }} 张表格 · {{ (preview.elapsedMs / 1000).toFixed(2) }} 秒</span>
        </div>
        <div class="smart-content" :class="{ 'smart-no-frame': !frame }">
            <div v-if="frame" class="smart-capture">
                <svg :viewBox="'0 0 ' + frame.width + ' ' + frame.height" role="img" aria-label="设备截图和字段位置">
                    <image :href="frame.dataUrl" :width="frame.width" :height="frame.height" />
                    <template v-for="f in draft.bindings" :key="f.label + f.column">
                        <rect v-if="cellFor(f)" v-bind="cellFor(f)?.bounds" class="smart-rect" />
                    </template>
                    <rect v-if="focus" class="smart-rect active" v-bind="focus" />
                </svg>
                <small>{{ frame.width }} × {{ frame.height }} · 单元格位置</small>
            </div>
            <div class="smart-fields">
                <p v-if="message" class="smart-warning" role="alert">{{ message }}</p>
                <div v-if="table" class="smart-results">
                    <div class="smart-toolbar">
                        <el-select v-if="preview && preview.tables.length > 1" v-model="index" style="width: 175px">
                            <el-option v-for="(t, i) in preview.tables" :key="i" :value="i"
                                :label="'表格 ' + (i + 1) + ' · ' + t.rows[0].label" />
                        </el-select>
                        <strong v-else>识别结果</strong>
                        <span>{{ table.rows.length }} 行 · {{ table.columns }} 个数值列</span>
                        <el-button link type="primary" :disabled="!!badLabels.size" @click="showJson = !showJson">
                            {{ showJson ? '返回表格' : '查看 JSON' }}
                        </el-button>
                    </div>
                    <p v-if="badLabels.size" class="smart-warning">存在重复行名，请切换到可唯一定位的列表。</p>
                    <pre v-if="showJson">{{ JSON.stringify(data, null, 4) }}</pre>
                    <div v-else class="smart-grid">
                        <table>
                            <thead>
                                <tr>
                                    <th>行名</th>
                                    <th v-for="n in table.columns" :key="n">数值 {{ n }}</th>
                                </tr>
                            </thead>
                            <tbody>
                                <tr v-for="(row, i) in table.rows" :key="i">
                                    <th scope="row" @mouseenter="focus = row.labelBounds">{{ row.label }}</th>
                                    <td v-for="(cell, col) in row.values" :key="col">
                                        <button type="button" :disabled="!cell || !!badLabels.size"
                                            :aria-pressed="!!binding(row.label, col)"
                                            :title="cell ? '置信度 ' + (cell.confidence * 100).toFixed(1) + '%' : '识别结果不确定'"
                                            @mouseenter="focus = cell?.bounds" @focus="focus = cell?.bounds"
                                            @click="toggle(row.label, col, cell)">
                                            <Icon v-if="binding(row.label, col)" name="check" :size="13" />
                                            {{ cell?.text || '待复核' }}
                                        </button>
                                    </td>
                                </tr>
                            </tbody>
                        </table>
                    </div>
                </div>
                <div class="smart-toolbar">
                    <strong>绑定字段 · {{ draft.bindings.length }}</strong>
                    <el-button v-if="draft.bindings.length" link @click="draft.bindings = []">清空选择</el-button>
                </div>
                <p v-if="!draft.bindings.length" class="helper">点击表格中的数值添加字段，再次点击可取消。</p>
                <div v-for="(f, i) in draft.bindings" :key="f.column + ':' + f.label"
                    class="smart-binding" @mouseenter="focus = cellFor(f)?.bounds">
                    <div>
                        <strong>{{ f.label }}</strong>
                        <small>数值 {{ f.column + 1 }} {{ cellFor(f)?.text }}</small>
                    </div>
                    <el-input v-model.trim="f.variable" :aria-label="f.label + '变量名'" placeholder="变量名" />
                    <el-select v-model="f.read" :aria-label="f.label + '读取类型'">
                        <el-option v-for="(name, key) in readLabels" :key="key" :value="key"
                            :label="key === 'text' || key === 'number' || cellFor(f)?.[key] == null
                                ? name : name + ' ' + cellFor(f)?.[key]"
                            :disabled="!!cellFor(f) && cellFor(f)?.[key] == null" />
                    </el-select>
                    <el-button link :aria-label="'移除' + f.label" @click="draft.bindings.splice(i, 1)">
                        <Icon name="close" :size="16" />
                    </el-button>
                </div>
                <div class="smart-toolbar">
                    <strong>整表变量</strong>
                    <el-input v-model.trim="draft.output" aria-label="整表变量" style="max-width: 155px" />
                    <span>百分比按显示值读取。用 / 分隔的两个数可选左值或右值。</span>
                </div>
            </div>
        </div>
        <template #footer>
            <span class="smart-footer-hint" :class="{ 'smart-warning': error && draft.bindings.length }">
                {{ error || '配置应用到当前节点后，请保存任务。' }}
            </span>
            <el-button @click="opened = false">取消</el-button>
            <el-button type="primary" :disabled="busy || !!error || !!message" @click="apply(draft)">应用配置</el-button>
        </template>
    </el-dialog>
</template>

<style scoped src="./smart-ocr.css"></style>
