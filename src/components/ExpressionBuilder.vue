<script setup lang="ts">
import { ref } from 'vue';
const model = defineModel<string>({ default: '' });
defineProps<{ variables?: string[] }>();
const left = ref(''),
  operator = ref('>'),
  right = ref('0'),
  join = ref('&&');
function add() {
  const expression = `${left.value} ${operator.value} ${right.value}`;
  model.value =
    model.value && model.value !== 'true'
      ? `(${model.value}) ${join.value} (${expression})`
      : expression;
}
function insert(value: string) {
  model.value = `${model.value} ${value}`.trim();
}
</script>
<template>
  <div class="expression-builder">
    <el-input
      v-model="model"
      type="textarea"
      :rows="3"
      placeholder="shield.number + archer.number > 0"
    />
    <div class="expression-chips">
      <button
        v-for="op in ['+', '-', '*', '/', '&&', '||', '(', ')']"
        :key="op"
        type="button"
        @click="insert(op)"
      >
        {{ op === '&&' ? 'AND' : op === '||' ? 'OR' : op }}
      </button>
    </div>
    <el-collapse
      ><el-collapse-item title="使用条件构建器" name="builder"
        ><div class="builder-form">
          <el-select
            v-model="left"
            allow-create
            filterable
            default-first-option
            placeholder="变量 / 识别结果"
            ><el-option
              v-for="item in variables || []"
              :key="item"
              :label="item"
              :value="item" /></el-select
          ><el-select v-model="operator"
            ><el-option
              v-for="item in ['>', '>=', '<', '<=', '==', '!=']"
              :key="item"
              :value="item"
              :label="item" /></el-select
          ><el-input v-model="right" placeholder='数值 / 变量 / "文字"' /><el-radio-group
            v-model="join"
            size="small"
            ><el-radio-button value="&&">并且 AND</el-radio-button
            ><el-radio-button value="||">或者 OR</el-radio-button></el-radio-group
          ><el-button size="small" :disabled="!left" @click="add">添加条件</el-button>
        </div>
        <p class="helper">
          存在性可比较 match.found == true；文字使用双引号，例如 ocr.text ==
          "完成"。数字无法解析时为 null。
        </p></el-collapse-item
      ></el-collapse
    >
  </div>
</template>
