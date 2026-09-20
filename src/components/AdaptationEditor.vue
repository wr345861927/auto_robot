<script setup lang="ts">
import { computed, ref } from 'vue';
import { ElMessage } from 'element-plus';
import { ipc, native, useAppStore } from '../store';
import type { Calibration, Frame, Rect } from '../types';
const params = defineModel<Record<string, any>>({ required: true });
const props = defineProps<{ calibration?: Calibration }>();
const app = useAppStore();
const busy = ref(false);
const mode = computed({
  get: () => params.value.adaptation?.mode || 'stretch',
  set: (value: string) => {
    params.value.adaptation = { mode: value, threshold: 0.9 };
  },
});
const assetId = computed({
  get: () => params.value.adaptation?.assetId || '',
  set: (value: string) => {
    params.value.adaptation.assetId = value;
    delete params.value.adaptation.referenceRect;
  },
});
async function recordAnchor() {
  const target = params.value;
  const anchor = target.adaptation;
  const id = assetId.value;
  const serial = app.selectedSerial;
  const calibration = props.calibration;
  if (!calibration) {
    ElMessage.warning('请先在任务设置记录制作设备的屏幕尺寸');
    return;
  }
  busy.value = true;
  try {
    const frame = await ipc<Frame>('capture_screen', { serial, fresh: true });
    if (frame.width !== calibration.width || frame.height !== calibration.height)
      throw new Error('当前设备尺寸与任务参考尺寸不同，请在制作设备记录锚点');
    const result = await ipc<{ found: boolean; bounds?: Rect; reason?: string }>('inspect_frame', {
      frameId: frame.id,
      kind: 'match',
      params: { assetIds: [id], threshold: anchor.threshold ?? 0.9, requireUnique: true },
    });
    if (
      params.value !== target ||
      target.adaptation !== anchor ||
      anchor.assetId !== id ||
      app.selectedSerial !== serial ||
      props.calibration !== calibration
    )
      throw new Error('节点、素材或设备已切换，请重新记录');
    if (!result.found || !result.bounds)
      throw new Error(
        result.reason === 'ambiguous'
          ? '画面中存在多个相似锚点，请选择更有区分度的素材'
          : '没有找到锚点，请打开对应页面后重试',
      );
    Object.assign(anchor, {
      referenceRect: result.bounds,
      referenceWidth: frame.width,
      referenceHeight: frame.height,
    });
    await app.refresh();
    ElMessage.success('已记录锚点；其他设备运行时将自动重新定位');
  } catch (error) {
    ElMessage.error(String(error));
  } finally {
    busy.value = false;
  }
}
</script>
<template>
  <div class="property-section">跨设备适配</div>
  <el-form-item label="区域与坐标的定位方式">
    <el-select v-model="mode" style="width: 100%">
      <el-option value="stretch" label="按整屏宽高比例" />
      <el-option value="top" label="靠顶部（尺寸随宽度缩放）" />
      <el-option value="center" label="居中（尺寸随宽度缩放）" />
      <el-option value="bottom" label="靠底部（尺寸随宽度缩放）" />
      <el-option value="anchor" label="跟随图片锚点" />
    </el-select>
  </el-form-item>
  <p class="helper">
    在制作设备框选区域或取点，再选择它随屏幕变化的位置。此设置用于识别区域、固定点击和滑动；识别目标点击直接使用当前定位结果。
  </p>
  <template v-if="mode === 'anchor'">
    <el-form-item label="当前页面的稳定图片锚点">
      <el-select v-model="assetId" filterable style="width: 100%">
        <el-option
          v-for="asset in app.assets"
          :key="asset.id"
          :value="asset.id"
          :label="asset.name"
        />
      </el-select>
    </el-form-item>
    <el-form-item label="锚点匹配阈值">
      <el-input-number v-model="params.adaptation.threshold" :min="0.5" :max="1" :step="0.01" />
    </el-form-item>
    <el-button
      :loading="busy"
      :disabled="!native || !assetId || !app.selectedSerial"
      @click="recordAnchor"
      >在当前设备定位并记录锚点</el-button
    >
    <p class="helper" v-if="params.adaptation.referenceRect">
      已记录 {{ params.adaptation.referenceWidth }} ×
      {{ params.adaptation.referenceHeight }} 上的锚点。锚点与目标区域需在同一页面，保持相对位置。
    </p>
    <p class="helper" v-else>
      在制作设备打开对应页面后记录一次。锚点找不到或出现多个相似目标时，任务不会继续该动作。
    </p>
  </template>
</template>
