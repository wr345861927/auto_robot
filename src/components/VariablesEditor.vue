<script setup lang="ts">
import { ref, watch } from 'vue';
import Icon from './Icon.vue';
const model = defineModel<Record<string, any>>({ required: true });
interface VariableRow {
  name: string;
  type: string;
  value: any;
}
const rows = ref<VariableRow[]>(
    Object.entries(model.value).map(([name, value]) => ({
      name,
      type:
        typeof value === 'boolean'
          ? 'boolean'
          : typeof value === 'number'
            ? 'number'
            : typeof value === 'string'
              ? 'string'
              : 'json',
      value: typeof value === 'object' ? JSON.stringify(value) : value,
    })),
  ),
  error = ref('');
const labels: Record<string, string> = {
  useStaminaItems: '自动使用体力道具',
  autoClaimStamina: '自动领取体力',
  rounds: '执行轮数',
  attempts: '洗炼次数',
  durationSecs: '持续时长（秒）',
  shieldGain: '盾生增益',
  archerGain: '弓穿增益',
};
function changeType(row: VariableRow) {
  row.value =
    row.type === 'boolean' ? false : row.type === 'number' ? 0 : row.type === 'json' ? '{}' : '';
}
function sync() {
  const value: Record<string, any> = {};
  error.value = '';
  for (const row of rows.value) {
    if (!row.name.trim()) continue;
    if (!/^[A-Za-z_][A-Za-z0-9_]*$/.test(row.name)) {
      error.value = '变量名需使用英文字母、数字或下划线，以字母或下划线开头。';
      return;
    }
    if (row.name in value) {
      error.value = `变量名重复：${row.name}`;
      return;
    }
    try {
      value[row.name] =
        row.type === 'json'
          ? JSON.parse(row.value)
          : row.type === 'number'
            ? Number(row.value)
            : row.type === 'boolean'
              ? !!row.value
              : String(row.value);
    } catch {
      error.value = `${row.name} 的高级值不是有效 JSON`;
      return;
    }
  }
  model.value = value;
}
watch(rows, sync, { deep: true });
defineExpose({
  validate: () => {
    sync();
    return !error.value;
  },
});
</script>
<template>
  <div class="variables-editor">
    <div v-for="(row, index) in rows" :key="index" class="variable-row">
      <div class="variable-name">
        <el-input v-model="row.name" placeholder="变量名称" /><small v-if="labels[row.name]">{{
          labels[row.name]
        }}</small>
      </div>
      <el-select v-model="row.type" @change="changeType(row)" class="variable-type"
        ><el-option label="数字" value="number" /><el-option
          label="开关"
          value="boolean" /><el-option label="文字" value="string" /><el-option
          v-if="row.type === 'json'"
          label="高级值"
          value="json"
      /></el-select>
      <div class="variable-value">
        <el-switch
          v-if="row.type === 'boolean'"
          v-model="row.value"
          active-text="开启"
          inactive-text="关闭"
        /><el-input-number
          v-else-if="row.type === 'number'"
          v-model="row.value"
          controls-position="right"
        /><el-input v-else v-model="row.value" placeholder="变量值" />
      </div>
      <button type="button" class="icon-button" aria-label="删除变量" @click="rows.splice(index, 1)">
        <Icon name="trash" :size="15" />
      </button>
    </div>
    <el-button plain size="small" @click="rows.push({ name: '', type: 'number', value: 0 })"
      ><Icon name="plus" :size="14" />添加变量</el-button
    ><el-alert
      v-if="error"
      :title="error"
      type="error"
      :closable="false"
      style="margin-top: 10px"
    />
    <p class="helper">变量可在条件与计算节点中直接引用。运行开始时固定当前配置。</p>
  </div>
</template>
