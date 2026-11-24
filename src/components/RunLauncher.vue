<script setup lang="ts">
import { computed, ref } from 'vue';
import { useAppStore, ipc, attempt } from '../store';
import type { TaskDefinition } from '../types';
import { effectiveCapturePolicy } from '../types';
import { portabilityWarnings } from '../calibration';
import Icon from './Icon.vue';
const props = defineProps<{ task: TaskDefinition }>();
const app = useAppStore(),
  visible = ref(false),
  busy = ref(false),
  serial = ref(''),
  stepMode = ref(false);
const errors = ref<string[]>([]);
const devices = computed(() => app.connected);
const device = computed(() => devices.value.find((d) => d.serial === serial.value));
const capturePolicy = computed(() => effectiveCapturePolicy(props.task, app.settings));
const resolutionWarnings = computed(() => {
  const calibration = props.task.calibration;
  if (!calibration || !calibration.width || !calibration.height) return [];
  const label = (w?: number, h?: number) => (w && h ? `${w}×${h}` : '未知');
  const warnings: string[] = [];
  const target = device.value;
  if (
    target?.width &&
    target.height &&
    (target.width !== calibration.width || target.height !== calibration.height)
  ) {
    warnings.push(
      `目标设备分辨率 ${label(target.width, target.height)} 与任务校准 ${label(calibration.width, calibration.height)} 不一致，将按节点布局和图片锚点自动适配。识别目标使用当前设备坐标。`,
    );
  }
  if (
    target?.width &&
    target.height &&
    Math.abs(target.width / target.height - calibration.width / calibration.height) > 0.005
  )
    warnings.push(...portabilityWarnings(props.task, app.tasks));
  return warnings;
});
async function open() {
  serial.value = app.selectedSerial || devices.value[0]?.serial || '';
  visible.value = true;
  errors.value = (await attempt(() => ipc<string[]>('validate_task', { task: props.task }))) || [];
}
async function start() {
  busy.value = true;
  await attempt(async () => {
    await ipc('start_run', {
      taskId: props.task.id,
      serial: serial.value,
      stepMode: stepMode.value,
    });
    visible.value = false;
  }, '任务已加入设备队列');
  busy.value = false;
}
</script>
<template>
  <el-button type="primary" @click.stop="open"><Icon name="play" :size="14" />运行</el-button
  ><el-dialog v-model="visible" title="运行任务" width="450" append-to-body
    ><div class="dialog-task">
      <strong>{{ task.name }}</strong>
      <p>同一设备的任务依次执行；任务内可使用并行分支，不同设备可同时运行。</p>
      <p>
        本次取屏：{{
          capturePolicy.screenSource === 'video'
            ? `视频流 ${capturePolicy.streamFps} FPS`
            : '截图缓存'
        }}{{
          task.capturePolicy ? '，沿用任务配置' : '，沿用本机默认'
        }}。子流程和并行分支使用同一策略，加入队列后固定。
      </p>
    </div>
    <el-form label-position="top"
      ><el-form-item label="目标设备"
        ><el-select v-model="serial" placeholder="选择已连接设备" style="width: 100%"
          ><el-option
            v-for="device in devices"
            :key="device.serial"
            :value="device.serial"
            :label="`${app.deviceName(device.serial)} · ${device.serial}`" /></el-select></el-form-item
      ><el-form-item
        ><el-checkbox v-model="stepMode">以单步调试模式启动</el-checkbox></el-form-item
      ></el-form
    ><el-alert
      v-if="!devices.length"
      title="尚无已授权的设备，请先在设备工作台连接。"
      :closable="false"
      type="warning"
    /><el-alert
      v-for="(warning, i) in resolutionWarnings"
      :key="`resolution-${i}`"
      :title="warning"
      :closable="false"
      type="warning"
    /><el-alert
      v-for="(error, i) in errors"
      :key="i"
      :title="error"
      :closable="false"
      type="error"
    /><template #footer
      ><el-button @click="visible = false">取消</el-button
      ><el-button
        type="primary"
        :loading="busy"
        :disabled="!serial || !!errors.length"
        @click="start"
        >加入队列</el-button
      ></template
    ></el-dialog
  >
</template>
