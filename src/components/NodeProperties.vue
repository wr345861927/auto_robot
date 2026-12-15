<script setup lang="ts">
import { computed } from 'vue';
import { useAppStore } from '../store';
import { effectiveCapturePolicy, nodeMeta } from '../types';
import type { NodeDefinition, TaskDefinition } from '../types';
import ExpressionBuilder from './ExpressionBuilder.vue';
import Icon from './Icon.vue';
import MatchOptions from './MatchOptions.vue';
import { currentMatchMode, type MatchMode } from '../matching';
import AdaptationEditor from './AdaptationEditor.vue';
import SmartOcrEditor from './SmartOcrEditor.vue';
import { smartPaths, type SmartConfig } from '../smartOcr';
import { parallelVariablePaths } from '../parallel';
const node = defineModel<NodeDefinition>({ required: true });
const props = defineProps<{ task: TaskDefinition }>();
const emit = defineEmits<{
  inspect: [];
  remove: [];
  copy: [];
  entry: [];
  openSubflow: [id: string];
  addBranch: [];
  removeBranch: [id: string];
    checkpoint: [];
}>();
const app = useAppStore();
const params = computed(() => node.value.params);
function applySmart(config: SmartConfig) {
    emit('checkpoint');
    Object.assign(params.value, config);
}
const freshScreen = computed({
  get: () => params.value.freshScreen !== false,
  set: (value: boolean) => {
    params.value.freshScreen = value;
  },
});
const capturePolicy = computed(() => effectiveCapturePolicy(props.task, app.settings));
const screenCanChange = computed(
  () => freshScreen.value || capturePolicy.value.screenSource === 'video',
);
const randomPoint = computed({
  get: () => params.value.randomPoint !== false,
  set: (value: boolean) => {
    params.value.randomPoint = value;
  },
});
const matchTimeout = computed({
  get: () => params.value.timeoutMs ?? params.value.timeoutMaxMs ?? 10000,
  set: (value: number) => {
    params.value.timeoutMs = value;
    delete params.value.timeoutMinMs;
    delete params.value.timeoutMaxMs;
  },
});
const variables = computed(() => Array.from(new Set([
  ...Object.keys(props.task.variables),
  ...parallelVariablePaths(props.task, app.tasks),
  ...props.task.nodes.flatMap((n) =>
    n.type === 'smartOcr' ? smartPaths(n.params) : n.params.output && n.type !== 'parallel'
      ? [
          `${n.params.output}.found`,
          `${n.params.output}.text`,
          `${n.params.output}.number`,
          `${n.params.output}.score`,
        ]
      : [],
  ),
])));
const useCoords = computed({
  get: () => params.value.x !== undefined,
  set: (value: boolean) => {
    if (value) {
      params.value.x = 0;
      params.value.y = 0;
      delete params.value.target;
    } else {
      delete params.value.x;
      delete params.value.y;
      params.value.target = 'match';
    }
  },
});
const matchMode = computed({
    get: () => currentMatchMode(params.value),
    set: (value: MatchMode) => {
        params.value.matchMode = value;
    },
});
const scales = computed({
    get: () => params.value.scales ?? [1],
    set: (values: number[]) => {
        params.value.scales = values;
    },
});
</script>
<template>
  <div class="node-properties">
    <div class="properties-heading">
      <span :style="{ color: nodeMeta[node.type].color }"
        ><Icon :name="nodeMeta[node.type].icon" /></span
      ><strong>{{ nodeMeta[node.type].label }}</strong
      ><el-button aria-label="删除节点" link type="danger" @click="emit('remove')"
        ><Icon name="trash" :size="16"
      /></el-button>
    </div>
    <p class="helper">{{ nodeMeta[node.type].description }}</p>
    <el-form label-position="top" size="small"
      ><el-form-item label="节点名称"><el-input v-model="node.label" /></el-form-item
      ><el-form-item
        ><el-checkbox v-model="node.breakpoint">在此节点前暂停（断点）</el-checkbox></el-form-item
      >
      <div class="property-section">节点参数</div>
      <el-form-item label="取屏方式">
        <el-switch v-model="freshScreen" active-text="ADB 重新截图" inactive-text="使用当前画面" />
        <p class="helper">
          来源 · {{
            capturePolicy.screenSource === 'video'
              ? `视频流 ${capturePolicy.streamFps} FPS`
              : '截图缓存'
          }}{{ task.capturePolicy ? '' : '（本机默认）' }}
        </p>
      </el-form-item>
      <el-form-item
        v-if="['screenshot', 'match', 'ocr', 'locate'].includes(node.type)"
        label="结果变量"
        ><el-input v-model="params.output" placeholder="例如 match"
      /></el-form-item>
        <SmartOcrEditor
            v-if="node.type === 'smartOcr'"
            :key="node.id"
            :params="params"
            :task="task"
            :node-id="node.id"
            @apply="applySmart"
        />
      <template v-if="node.type === 'match'"
        ><el-form-item label="候选模板（匹配任意一个）"
          ><el-select
            v-model="params.assetIds"
            multiple
            filterable
            placeholder="选择素材"
            style="width: 100%"
            ><el-option
              v-for="asset in app.assets"
              :key="asset.id"
              :value="asset.id"
              :label="`${asset.name}${asset.calibrated ? '' : ' · 待校准'}`" /></el-select></el-form-item
        ><el-form-item label="匹配阈值"
          ><el-slider
            v-model="params.threshold"
            :min="0.1"
            :max="1"
            :step="0.01"
            show-input
            :show-input-controls="false" /></el-form-item
        ><el-form-item label="重复目标处理"
          ><el-checkbox v-model="params.requireUnique"
            >发现多个相似目标时不继续</el-checkbox
          ></el-form-item
        >
        <MatchOptions :key="node.id" v-model:mode="matchMode" v-model:scales="scales" :allow-legacy="matchMode === 'legacy'" />
        <div class="form-two">
          <el-form-item label="匹配超时 / ms"
            ><el-input-number
              v-model="matchTimeout"
              :disabled="!screenCanChange"
              :min="0"
              :max="300000"
              :precision="0"
              controls-position="right"
          /></el-form-item>
        </div>
        <div class="form-two">
          <el-form-item label="轮询 / ms"
            ><el-input-number
              v-model="params.pollIntervalMs"
              :disabled="!screenCanChange"
              :min="100"
              controls-position="right"
          /></el-form-item>
        </div>
        <p class="helper">
          {{ screenCanChange ? '未匹配且未超时时按间隔重试' : '截图缓存仅匹配一次' }}
        </p>
      </template>
      <template v-if="node.type === 'ocr'"
        ><el-form-item
          ><el-switch v-model="params.numeric" active-text="同时解析数字" /></el-form-item
        ><el-form-item label="最低识别置信度"
          ><el-slider v-model="params.minConfidence" :min="0" :max="1" :step="0.05" /></el-form-item
        ><el-form-item label="默认值"
          ><el-input v-model="params.defaultValue" placeholder="留空则不启用" clearable
        /></el-form-item>
        <p class="helper">识别失败用默认值，数字模式填数字</p>
      </template>
      <template v-if="['match', 'ocr'].includes(node.type)"
        ><el-form-item label="识别区域（原始截图像素）"
          ><div v-if="params.roi" class="roi-fields">
            <el-input-number
              v-for="key in ['x', 'y', 'width', 'height']"
              :key="key"
              v-model="params.roi[key]"
              :min="0"
              controls-position="right"
              :placeholder="key"
            /><el-button link @click="delete params.roi">清除区域</el-button>
          </div>
          <div v-else class="helper">
            {{ node.type === 'ocr' ? '请先框选 OCR 区域' : '默认搜索整个屏幕' }}
          </div></el-form-item
        ><el-button style="width: 100%" @click="emit('inspect')"
          ><Icon name="crop" :size="15" />从设备屏幕框选</el-button
        ></template
      >
      <AdaptationEditor
        v-if="
          (['match', 'ocr'].includes(node.type) && params.roi) ||
          node.type === 'swipe' ||
          (['click', 'longPress'].includes(node.type) && useCoords)
        "
        v-model="node.params"
        :calibration="task.calibration"
        :viewport-mode="task.viewportMode"
      />
      <template v-if="node.type === 'locate'"
        ><el-form-item label="定位字段"
          ><el-select v-model="params.field"
            ><el-option value="text" label="可见文字 text" /><el-option
              value="resourceId"
              label="资源标识 resource-id" /><el-option
              value="contentDesc"
              label="描述 content-desc" /></el-select></el-form-item
        ><el-form-item label="字段内容"><el-input v-model="params.value" /></el-form-item
        ><el-checkbox v-model="params.contains">包含匹配（关闭为完整匹配）</el-checkbox
        ><el-button style="margin-top: 12px" @click="emit('inspect')"
          >从控件树选择</el-button
        ></template
      >
      <template v-if="['click', 'longPress', 'swipe'].includes(node.type)">
        <div class="form-two">
          <el-form-item label="最小延迟 / ms">
            <el-input-number
              v-model="params.delayMinMs"
              :min="0"
              :max="3600000"
              :precision="0"
              placeholder="留空立即执行"
              controls-position="right"
            />
          </el-form-item>
          <el-form-item label="最大延迟 / ms">
            <el-input-number
              v-model="params.delayMaxMs"
              :min="0"
              :max="3600000"
              :precision="0"
              placeholder="留空立即执行"
              controls-position="right"
            />
          </el-form-item>
        </div>
        <p class="helper">范围内随机延迟，两项留空立即执行</p>
      </template>
      <template v-if="['click', 'longPress'].includes(node.type)"
        ><el-form-item
          ><el-switch v-model="useCoords" active-text="使用固定坐标" inactive-text="识别目标"
        /></el-form-item>
        <div v-if="useCoords" class="form-two">
          <el-form-item label="X"
            ><el-input-number v-model="params.x" :min="0" controls-position="right" /></el-form-item
          ><el-form-item label="Y"
            ><el-input-number v-model="params.y" :min="0" controls-position="right"
          /></el-form-item>
        </div>
        <el-form-item v-else label="目标变量名"
          ><el-input v-model="params.target" placeholder="match / target" /></el-form-item
        ><el-form-item v-if="node.type === 'click' && !useCoords" label="点击点位"
          ><el-switch v-model="randomPoint" active-text="随机点位" inactive-text="中心点" />
          <p class="helper">随机点位取自目标区域</p></el-form-item
        ><el-form-item v-if="node.type === 'longPress'" label="按住时长 / ms"
          ><el-input-number v-model="params.durationMs" :min="100" :max="60000" /></el-form-item
        ><el-checkbox v-model="params.consumable">此操作消耗道具（计入耗材上限）</el-checkbox
        ><el-button style="margin-top: 12px" @click="emit('inspect')"
          >从屏幕取点</el-button
        ></template
      >
      <template v-if="node.type === 'swipe'"
        ><div class="form-two">
          <el-form-item
            v-for="key in ['x1', 'y1', 'x2', 'y2']"
            :key="key"
            :label="{ x1: '起点 X', y1: '起点 Y', x2: '终点 X', y2: '终点 Y' }[key]"
            ><el-input-number v-model="params[key]" :min="0" controls-position="right"
          /></el-form-item>
        </div>
        <el-form-item label="滑动时长 / ms"
          ><el-input-number v-model="params.durationMs" :min="100" :max="60000" /></el-form-item
        ><el-button @click="emit('inspect')">在屏幕上绘制滑动</el-button></template
      >
      <el-form-item v-if="node.type === 'key'" label="系统按键"
        ><el-select v-model="params.code" allow-create filterable default-first-option
          ><el-option
            v-for="key in ['BACK', 'HOME', 'APP_SWITCH', 'ENTER', 'VOLUME_UP', 'VOLUME_DOWN']"
            :key="key"
            :value="key"
            :label="key" /></el-select
      ></el-form-item>
      <el-form-item v-if="node.type === 'text'" label="输入内容">
        <el-input v-model="params.text" type="textarea" :rows="3" />
      </el-form-item>
      <el-form-item v-if="node.type === 'launch'" label="Android 包名"
        ><el-input v-model="params.packageName" placeholder="com.example.app"
      /></el-form-item>
      <el-form-item v-if="node.type === 'wait'" label="等待时长 / ms"
        ><el-input-number v-model="params.durationMs" :min="0" :max="3600000"
      /></el-form-item>
      <template v-if="node.type === 'setVariable'"
        ><el-form-item label="变量名"
          ><el-input v-model="params.name" placeholder="result" /></el-form-item
      ></template>
      <el-form-item v-if="['condition', 'setVariable'].includes(node.type)" label="表达式"
        ><ExpressionBuilder v-model="params.expression" :variables="variables"
      /></el-form-item>
      <template v-if="['loop', 'subflow'].includes(node.type)"
        ><el-form-item label="执行子流程"
          ><el-select v-model="params.taskId" filterable style="width: 100%"
            ><el-option
              v-for="taskItem in app.tasks.filter((t) => t.id !== task.id)"
              :key="taskItem.id"
              :value="taskItem.id"
              :label="taskItem.name" /></el-select></el-form-item
        ><template v-if="node.type === 'loop'"
          ><div class="form-two">
            <el-form-item label="最多次数"
              ><el-input-number
                v-model="params.count"
                :min="0"
                :max="100000"
                controls-position="right" /></el-form-item
            ><el-form-item label="最多秒数"
              ><el-input-number
                v-model="params.durationSecs"
                :min="0"
                :max="86400"
                controls-position="right"
            /></el-form-item>
          </div>
          <p class="helper">至少一项大于零，达到任一上限即停</p>
          <el-form-item label="继续循环的条件（可选）"
            ><ExpressionBuilder
              v-model="params.whileExpression"
              :variables="variables" /></el-form-item></template
      ></template>
      <template v-if="node.type === 'parallel'">
        <el-form-item label="结果变量"><el-input v-model="params.output" /></el-form-item>
        <el-form-item v-for="branch in params.branches" :key="branch.id" label="分支名称">
          <div class="inline-form">
            <el-input v-model="branch.name" /><el-button
              :disabled="params.branches.length <= 2"
              @click="emit('removeBranch', branch.id)"
              >移除</el-button
            >
          </div>
        </el-form-item>
        <el-button :disabled="params.branches.length >= 4" @click="emit('addBranch')"
          >添加分支</el-button
        >
        <p class="helper">分支名须唯一，以文字或下划线开头</p>
      </template>
      <p v-if="node.type === 'join'" class="helper">分支报错且未接异常出口时暂停</p>
      <template v-if="node.type === 'subflow'">
        <el-form-item
          ><el-checkbox v-model="params.exclusive">独占设备执行</el-checkbox></el-form-item
        >
        <p class="helper">独占时，其他分支的设备操作排队</p>
      </template>
      <template v-if="node.type === 'end'"
        ><el-form-item label="结束状态"
          ><el-select v-model="params.status" placeholder="完成"
            ><el-option value="completed" label="完成" /><el-option
              value="failed"
              label="失败" /></el-select></el-form-item
        ><el-form-item label="结束消息"><el-input v-model="params.message" /></el-form-item
      ></template>
      <el-button
        v-if="['loop', 'subflow'].includes(node.type) && params.taskId"
        size="small"
        @click="emit('openSubflow', params.taskId)"
        >打开子流程，编辑内部节点</el-button
      >
      <el-form-item
        label="读取失败时重试次数"
        v-if="['screenshot', 'ocr', 'smartOcr', 'locate'].includes(node.type)"
      >
        <el-input-number v-model="params.retries" :min="0" :max="5" />
      </el-form-item>
    </el-form>
    <div class="property-footer">
      <el-button size="small" @click="emit('entry')" :disabled="task.entryNodeId === node.id">{{
        task.entryNodeId === node.id ? '当前起点' : '设为起点'
      }}</el-button
      ><el-button size="small" @click="emit('copy')"
        ><Icon name="copy" :size="13" />复制节点</el-button
      >
    </div>
  </div>
</template>
