<script setup lang="ts">
import { ref } from 'vue';
import { ElMessage, ElMessageBox } from 'element-plus';
import { attempt, ipc, native } from '../store';
import { readLabels, smartError, type SmartConfig, type SmartTemplate } from '../smartOcr';
import Icon from './Icon.vue';

const props = defineProps<{ config: SmartConfig }>();
const emit = defineEmits<{ apply: [config: SmartConfig] }>();
const opened = ref(false);
const templates = ref<SmartTemplate[]>([]);
const busy = ref(false);

async function openLibrary() {
    busy.value = true;
    const list = await attempt(() => ipc<SmartTemplate[]>('list_ocr_templates'));
    busy.value = false;
    if (list) {
        templates.value = list;
        opened.value = true;
    }
}

async function save() {
    const result = await ElMessageBox.prompt('只保存字段和变量，使用时将在当前设备重新定位。', '另存为识别模板', {
        confirmButtonText: '保存',
        cancelButtonText: '取消',
        inputPlaceholder: '输入模板名称',
        inputValidator: (value: string) => (!!value?.trim() && value.trim().length <= 64) || '请输入 1–64 个字符',
    }).catch(() => null);
    if (!result) {
        return;
    }
    busy.value = true;
    await attempt(() => ipc('save_ocr_template', { name: result.value.trim(), params: props.config }), '模板已保存');
    busy.value = false;
}

async function remove(item: SmartTemplate) {
    const ok = await ElMessageBox.confirm('删除「' + item.name + '」后，已配置的任务不受影响。', '删除识别模板', {
        confirmButtonText: '删除',
        cancelButtonText: '取消',
        type: 'warning',
    }).catch(() => false);
    if (!ok) {
        return;
    }
    busy.value = true;
    await attempt(async () => {
        await ipc('delete_ocr_template', { id: item.id });
        templates.value = templates.value.filter((t) => t.id !== item.id);
    });
    busy.value = false;
}

async function use(item: SmartTemplate) {
    if (props.config.bindings.length) {
        const confirmed = await ElMessageBox.confirm('将替换当前节点的字段和变量，是否继续？', '应用模板', {
            confirmButtonText: '应用',
            cancelButtonText: '取消',
        }).catch(() => false);
        if (!confirmed) {
            return;
        }
    }
    emit('apply', item);
    opened.value = false;
}
</script>

<template>
    <div class="template-buttons">
        <el-button :disabled="!native || busy" @click="openLibrary">
            <Icon name="folder" :size="15" />识别模板
        </el-button>
        <el-button v-if="config.bindings.length" :disabled="!native || busy || !!smartError(config)" @click="save">
            另存为模板
        </el-button>
    </div>
    <el-dialog v-model="opened" append-to-body title="识别模板" width="580px" class="smart-ocr-dialog">
        <el-empty v-if="!templates.length" description="配置字段后，点击「另存为模板」即可在其他任务使用。" />
        <section v-for="item in templates" :key="item.id" class="template-choice">
            <div>
                <strong>{{ item.name }}</strong>
                <p v-for="field in item.bindings" :key="field.variable" class="helper">
                    {{ field.label }} · 数值 {{ field.column + 1 }} · {{ readLabels[field.read] }}
                    → {{ field.variable }}.{{ field.read === 'text' ? 'text' : 'number' }}
                </p>
            </div>
            <el-button :disabled="busy" type="primary" plain @click="use(item)">应用</el-button>
            <el-button :disabled="busy" type="danger" link @click="remove(item)">删除</el-button>
        </section>
    </el-dialog>
</template>

<style scoped>
.template-buttons, .template-choice {
    display: flex;
    gap: 10px;
    align-items: center;
}
.template-buttons > button, .template-choice > div {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
}
.template-choice {
    padding: 14px 0;
    border-bottom: 1px solid var(--app-divider);
}
</style>
