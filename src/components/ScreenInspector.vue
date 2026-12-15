<script setup lang="ts">
import { computed, onUnmounted, ref, watch } from 'vue';
import { ElMessage } from 'element-plus';
import { useAppStore, ipc, attempt, native } from '../store';
import type { Calibration, Frame, Rect, UiNode } from '../types';
import Icon from './Icon.vue';
import MatchOptions from './MatchOptions.vue';
import { currentMatchMode, scaleLabel, type MatchMode } from '../matching';
const props = withDefaults(
  defineProps<{
    serial: string;
    interactive?: boolean;
    inspectKind?: string;
    initialAssetId?: string;
    inspectParams?: Record<string, any>;
    calibration?: Calibration;
    viewportMode?: 'screen' | 'blackBars';
  }>(),
  { interactive: false },
);
const emit = defineEmits<{
  selection: [
    value: {
      frame: Frame;
      rect?: Rect;
      point?: { x: number; y: number };
      swipe?: { x1: number; y1: number; x2: number; y2: number };
      ui?: UiNode;
    },
  ];
}>();
const app = useAppStore(),
  frame = ref<Frame>(),
  busy = ref(false),
  imageEl = ref<HTMLImageElement>(),
  mode = ref('point'),
  auto = ref(true),
  drag = ref<{ x: number; y: number }>(),
  rect = ref<Rect>(),
  point = ref<{ x: number; y: number }>(),
  swipe = ref<{ x1: number; y1: number; x2: number; y2: number }>(),
  assetName = ref('新素材'),
  assetIds = ref<string[]>([]),
  assetImages = ref<Record<string, string>>({}),
  previewLoading = ref(false),
  expandedPanels = ref<string[]>([]),
  result = ref<any>(),
  uiNodes = ref<UiNode[]>([]),
  inspectTab = ref('match'),
  controlText = ref('');
let timer: ReturnType<typeof setInterval> | undefined;
// 实时操作：手势直接写入视频流控制通道，按顺序发送并合并连续的移动事件。
let touchQueue: { action: string; x: number; y: number }[] = [],
  touchBusy = false,
  touchFailed = false;
const threshold = ref(0.85),
  matchMode = ref<MatchMode>('smart'),
  scales = ref<number[]>([1]),
  numeric = ref(true),
  minConfidence = ref(0.6),
  inspecting = ref(false);
const selectedAssets = computed(() =>
  assetIds.value.flatMap((id) => {
    const asset = app.assets.find((item) => item.id === id);
    return asset ? [asset] : [];
  }),
);
watch(
  selectedAssets,
  async (assets, _, onCleanup) => {
    let cancelled = false;
    onCleanup(() => {
      cancelled = true;
    });
    assetImages.value = {};
    previewLoading.value = assets.length > 0;
    const images = await Promise.all(
      assets.map(async (asset) => {
        const image = await attempt(() => ipc<string>('asset_image', { id: asset.id }));
        return [asset.id, image || ''] as const;
      }),
    );
    if (cancelled) return;
    assetImages.value = Object.fromEntries(images);
    previewLoading.value = false;
  },
  { immediate: true },
);
const debugError = computed(() => {
  if (
    rect.value &&
    (!(rect.value.width > 0 && rect.value.height > 0) || rect.value.x < 0 || rect.value.y < 0)
  )
    return '请框选有效的识别区域，或清除区域后使用全屏。';
    if (inspectTab.value === 'match' && !scales.value.length) {
        return '缩放倍数需要 1 至 32 个 0.1 至 5 之间的数字。';
    }
  return '';
});
function configuredRect() {
  const roi = props.inspectParams?.roi;
  return roi && ['x', 'y', 'width', 'height'].every((key) => typeof roi[key] === 'number')
    ? { x: roi.x, y: roi.y, width: roi.width, height: roi.height }
    : undefined;
}
function loadInspectionParams() {
  const params = props.inspectParams || {};
  inspectTab.value = props.inspectKind === 'ocr' ? 'ocr' : 'match';
  assetIds.value = props.initialAssetId
    ? [props.initialAssetId]
    : Array.isArray(params.assetIds)
      ? [...params.assetIds]
      : [];
  if (props.initialAssetId) expandedPanels.value = ['inspect'];
  threshold.value = typeof params.threshold === 'number' ? params.threshold : 0.85;
    matchMode.value = currentMatchMode(params);
    scales.value = Array.isArray(params.scales) ? [...params.scales] : [1];
  numeric.value = typeof params.numeric === 'boolean' ? params.numeric : true;
  minConfidence.value = typeof params.minConfidence === 'number' ? params.minConfidence : 0.6;
  rect.value = configuredRect();
  result.value = undefined;
}
const active = computed(() =>
  app.running.find((r) => r.deviceSerial === props.serial && r.status === 'running'),
);
const canOperate = computed(() => !!props.serial && !active.value);
const rectStyle = computed(() =>
  rect.value && frame.value
    ? {
        left: `${(rect.value.x / frame.value.width) * 100}%`,
        top: `${(rect.value.y / frame.value.height) * 100}%`,
        width: `${(rect.value.width / frame.value.width) * 100}%`,
        height: `${(rect.value.height / frame.value.height) * 100}%`,
      }
    : {},
);
const pointStyle = computed(() =>
  point.value && frame.value
    ? {
        left: `${(point.value.x / frame.value.width) * 100}%`,
        top: `${(point.value.y / frame.value.height) * 100}%`,
      }
    : {},
);
async function sendTouch(action: string, x: number, y: number) {
  if (!frame.value) return;
  try {
    await ipc('touch_screen', {
      serial: props.serial,
      action,
      x,
      y,
      width: frame.value.width,
      height: frame.value.height,
    });
  } catch (error) {
    // A failed gesture is reported once; dragging continues to be usable.
    if (!touchFailed) {
      touchFailed = true;
      ElMessage.error(String(error));
    }
  }
}
function drainTouch() {
  if (touchBusy) return;
  touchBusy = true;
  void (async () => {
    try {
      while (touchQueue.length) {
        const item = touchQueue.shift()!;
        await sendTouch(item.action, item.x, item.y);
      }
    } finally {
      touchBusy = false;
    }
  })();
}
function pushTouch(action: string, x: number, y: number) {
  const last = touchQueue[touchQueue.length - 1];
  // Only the newest move position matters; down and up keep their order.
  if (action === 'move' && last?.action === 'move') {
    last.x = x;
    last.y = y;
  } else {
    touchQueue.push({ action, x, y });
  }
  drainTouch();
}
function releasePointer(e: PointerEvent) {
  if (imageEl.value?.hasPointerCapture(e.pointerId))
    imageEl.value.releasePointerCapture(e.pointerId);
}
async function capture(fresh = true) {
  if (!props.serial || busy.value || !native) return;
  busy.value = true;
  // 实时操作必须使用视频流：它是唯一具备输入控制通道的低延迟来源。
  const videoOnly = !fresh && (app.settings.screenSource === 'video' || mode.value === 'operate');
  const value = await attempt(() =>
    ipc<Frame>('capture_screen', { serial: props.serial, fresh, videoOnly }),
  );
  if (value && value.serial === props.serial) {
    if (frame.value && (frame.value.width !== value.width || frame.value.height !== value.height)) {
      rect.value = undefined;
      point.value = undefined;
      swipe.value = undefined;
    }
    result.value = undefined;
    frame.value = value;
  }
  if (!value) auto.value = false;
  busy.value = false;
}
watch(
  () => props.serial,
  () => {
    frame.value = undefined;
    rect.value = configuredRect();
    point.value = undefined;
    swipe.value = undefined;
    result.value = undefined;
    uiNodes.value = [];
    auto.value = true;
    capture(false);
  },
  { immediate: true },
);
watch(() => [props.inspectKind, props.inspectParams, props.initialAssetId], loadInspectionParams, {
  immediate: true,
});
watch(mode, (value) => {
  if (value !== 'operate') return;
  touchQueue = [];
  touchFailed = false;
  // Live frames keep the preview in step with the device during operation.
  auto.value = true;
  capture(false);
});
watch(
  () => [auto.value, app.settings.screenSource, app.settings.previewIntervalMs] as const,
  ([value]) => {
    if (timer) clearInterval(timer);
    if (value) {
      capture(false);
      timer = setInterval(
        () => {
          // A gesture in progress owns the video session; periodic frames would
          // contend with input delivery and stall the drag.
          if (mode.value === 'operate' && (drag.value || touchBusy)) return;
          capture(false);
        },
        Math.max(500, app.settings.previewIntervalMs),
      );
    }
  },
  { immediate: true },
);
onUnmounted(() => {
  if (timer) clearInterval(timer);
  // Never leave the device holding a finger when this panel goes away.
  if (drag.value && mode.value === 'operate') {
    pushTouch('cancel', point.value?.x ?? 0, point.value?.y ?? 0);
  }
});
function coords(e: PointerEvent) {
  if (!frame.value || !imageEl.value) return;
  const box = imageEl.value.getBoundingClientRect();
  return {
    x: Math.round(
      Math.max(
        0,
        Math.min(frame.value.width - 1, ((e.clientX - box.left) / box.width) * frame.value.width),
      ),
    ),
    y: Math.round(
      Math.max(
        0,
        Math.min(frame.value.height - 1, ((e.clientY - box.top) / box.height) * frame.value.height),
      ),
    ),
  };
}
function down(e: PointerEvent) {
  const p = coords(e);
  if (!p) return;
  if (mode.value === 'operate') {
    if (!canOperate.value) {
      ElMessage.warning('请先暂停此设备正在运行的任务');
      return;
    }
    drag.value = p;
    point.value = p;
    touchFailed = false;
    imageEl.value?.setPointerCapture(e.pointerId);
    pushTouch('down', p.x, p.y);
    return;
  }
  auto.value = false;
  drag.value = p;
  point.value = p;
  rect.value = undefined;
  swipe.value = undefined;
  imageEl.value?.setPointerCapture(e.pointerId);
}
function move(e: PointerEvent) {
  if (!drag.value) return;
  const p = coords(e);
  if (!p) return;
  if (mode.value === 'operate') {
    point.value = p;
    pushTouch('move', p.x, p.y);
    return;
  }
  if (mode.value === 'rect')
    rect.value = {
      x: Math.min(drag.value.x, p.x),
      y: Math.min(drag.value.y, p.y),
      width: Math.abs(p.x - drag.value.x),
      height: Math.abs(p.y - drag.value.y),
    };
  else if (mode.value === 'swipe')
    swipe.value = { x1: drag.value.x, y1: drag.value.y, x2: p.x, y2: p.y };
  else point.value = p;
}
function up(e: PointerEvent) {
  if (!drag.value) return;
  const p = coords(e);
  drag.value = undefined;
  releasePointer(e);
  if (mode.value === 'operate') {
    if (p) {
      point.value = p;
      pushTouch('up', p.x, p.y);
      // The stream fences the next frame after a gesture, so this refresh shows
      // the device's reaction to the gesture that just finished. It runs after
      // the queued events, never interleaved with them.
      void (async () => {
        while (touchBusy || touchQueue.length) await new Promise((r) => setTimeout(r, 10));
        if (mode.value === 'operate' && !drag.value) capture(false);
      })();
    }
    return;
  }
  move(e);
  publish();
}
function cancel(e: PointerEvent) {
  if (!drag.value) return;
  const p = coords(e);
  drag.value = undefined;
  releasePointer(e);
  if (mode.value === 'operate') pushTouch('cancel', p?.x ?? 0, p?.y ?? 0);
}
function publish(ui?: UiNode) {
  if (frame.value)
    emit('selection', {
      frame: frame.value,
      rect: rect.value,
      point: point.value,
      swipe: swipe.value,
      ui,
    });
}
async function manual(type: string, params: Record<string, unknown> = {}) {
  await attempt(async () => {
    await ipc('manual_action', { serial: props.serial, action: { type, ...params } });
    await capture(app.settings.screenSource !== 'video');
  });
}
async function crop() {
  if (!frame.value || !rect.value?.width || !rect.value?.height) return;
  await attempt(async () => {
    await ipc('crop_asset', {
      frameId: frame.value!.id,
      name: assetName.value,
      rect: rect.value,
      viewportMode: props.viewportMode,
    });
    await app.refresh();
  }, '素材已保存，请进行图片匹配验证');
}
async function inspect() {
  if (!frame.value || inspecting.value || debugError.value) return;
  auto.value = false;
  inspecting.value = true;
  const frameId = frame.value.id,
    kind = inspectTab.value;
  const params =
    kind === 'match'
      ? {
          assetIds: [...assetIds.value],
          threshold: threshold.value,
          scales: scales.value,
          matchMode: matchMode.value,
          originalOnly: !!props.initialAssetId,
          requireUnique: props.inspectParams?.requireUnique ?? true,
          roi: rect.value,
          viewportMode: props.viewportMode,
        }
      : {
          roi: rect.value,
          numeric: numeric.value,
          minConfidence: minConfidence.value,
          viewportMode: props.viewportMode,
        };
  try {
    const value = await attempt(() => ipc('inspect_frame', { frameId, kind, params }));
    if (frame.value?.id === frameId) result.value = value;
    else if (value) ElMessage.info('截图已刷新，请重新验证当前画面');
    if (value) await app.refresh();
  } finally {
    inspecting.value = false;
  }
}
async function previewAdaptation() {
  if (!frame.value || !props.inspectParams || inspecting.value) return;
  auto.value = false;
  inspecting.value = true;
  const frameId = frame.value.id;
  const kind = ['match', 'ocr'].includes(props.inspectKind || '') ? props.inspectKind : 'geometry';
  try {
    const value = await attempt(() =>
      ipc('inspect_frame', {
        frameId,
        kind,
        params: {
          ...props.inspectParams,
          previewKind: props.inspectKind,
          ...(props.calibration
            ? {
                calibrationWidth: props.calibration.width,
                calibrationHeight: props.calibration.height,
                calibrationViewport: props.calibration.viewport,
              }
            : {}),
          viewportMode: props.viewportMode,
        },
      }),
    );
    if (frame.value?.id === frameId) {
      result.value = value;
      expandedPanels.value = ['inspect'];
    }
  } finally {
    inspecting.value = false;
  }
}
async function uiTree() {
  auto.value = false;
  uiNodes.value =
    (await attempt(() => ipc<UiNode[]>('get_ui_tree', { serial: props.serial }))) || [];
  if (!uiNodes.value.length)
    ElMessage.info('当前界面没有可用控件。游戏界面可使用图片或 OCR 定位。');
}
function selectUi(ui: UiNode) {
  rect.value = ui.bounds;
  point.value = {
    x: Math.round(ui.bounds.x + ui.bounds.width / 2),
    y: Math.round(ui.bounds.y + ui.bounds.height / 2),
  };
  publish(ui);
}
</script>
<template>
  <div class="screen-inspector">
    <div class="screen-toolbar">
      <div class="actions">
        <el-button size="small" :disabled="!serial" :loading="busy" @click="capture()"
          ><Icon name="refresh" :size="14" />截图</el-button
        ><el-checkbox v-model="auto" :disabled="!serial" size="small">自动刷新</el-checkbox>
      </div>
      <el-radio-group v-model="mode" size="small"
        ><el-radio-button value="point">坐标</el-radio-button
        ><el-radio-button value="rect">框选</el-radio-button
        ><el-radio-button value="swipe">滑动</el-radio-button
        ><el-radio-button v-if="interactive" value="operate">操作</el-radio-button></el-radio-group
      >
    </div>
    <div class="screen-stage" :class="{ 'has-frame': !!frame }">
      <div v-if="frame" class="screen-image-wrap">
        <img
          ref="imageEl"
          :src="frame.dataUrl"
          class="device-screen"
          draggable="false"
          alt="Android 当前屏幕"
          @pointerdown.left="down"
          @pointermove="move"
          @pointerup="up"
          @pointercancel="cancel"
        />
        <svg
          v-if="result && frame"
          class="adaptation-overlay"
          :viewBox="`0 0 ${frame.width} ${frame.height}`"
        >
          <rect
            v-if="result.viewport"
            :x="result.viewport.x"
            :y="result.viewport.y"
            :width="result.viewport.width"
            :height="result.viewport.height"
            fill="none"
            stroke="#4264eb"
            stroke-width="4"
            stroke-dasharray="14 8"
          />
          <rect
            v-if="result.roi || result.bounds"
            :x="(result.roi || result.bounds).x"
            :y="(result.roi || result.bounds).y"
            :width="(result.roi || result.bounds).width"
            :height="(result.roi || result.bounds).height"
            fill="none"
            stroke="#16a34a"
            stroke-width="4"
          />
          <circle
            v-if="Number.isFinite(result.x) && Number.isFinite(result.y)"
            :cx="result.x"
            :cy="result.y"
            r="10"
            fill="#16a34a"
          />
          <template v-if="Number.isFinite(result.x1)">
            <line
              :x1="result.x1"
              :y1="result.y1"
              :x2="result.x2"
              :y2="result.y2"
              stroke="#16a34a"
              stroke-width="5"
            />
            <circle :cx="result.x1" :cy="result.y1" r="9" fill="#16a34a" />
            <circle
              :cx="result.x2"
              :cy="result.y2"
              r="9"
              fill="none"
              stroke="#16a34a"
              stroke-width="4"
            />
          </template>
        </svg>
        <div v-if="rect" class="selection-rect" :style="rectStyle" />
        <div v-if="point && !rect" class="selection-point" :style="pointStyle" />
      </div>
      <div v-else class="empty-state">
        <div class="preview-phone">
          <div class="preview-phone-camera" />
          <Icon name="link" :size="30" />
          <div class="preview-phone-bottom" />
        </div>
        <h3>等待设备连接</h3>
        <p>连接设备后，屏幕将显示在这里<br />支持框选区域、坐标取点与识别调试</p>
        <span class="keyboard-hint">ADB 截图 · 原始像素</span>
      </div>
    </div>
    <div v-if="frame" class="screen-coordinates">
      <span v-if="result?.viewport">蓝色虚线：当前内容区；绿色：识别或动作位置</span>
      <span
        >{{ frame.width }} × {{ frame.height }}
        <template v-if="rect">
          · 区域 {{ rect.x }}, {{ rect.y }}, {{ rect.width }}, {{ rect.height }}</template
        ><template v-else-if="point"> · 坐标 {{ point.x }}, {{ point.y }}</template
        ><template v-if="swipe"> → {{ swipe.x2 }}, {{ swipe.y2 }}</template></span
      ><span>{{ new Date(frame.capturedAt).toLocaleTimeString() }}</span>
    </div>
    <div v-if="interactive && mode === 'operate'" class="screen-manual">
      <span class="helper"
        >在画面上按下并拖动即可实时操作设备，手势直接发送到手机，无需再点击按钮。<template
          v-if="app.settings.screenSource !== 'video'"
        >
          该模式固定使用视频流取屏，请保持设备连接稳定。</template
        ></span
      >
    </div>
    <div v-if="interactive" class="screen-manual">
      <el-button size="small" :disabled="!canOperate" @click="manual('key', { code: 'BACK' })"
        >返回</el-button
      ><el-button size="small" :disabled="!canOperate" @click="manual('key', { code: 'HOME' })"
        >主页</el-button
      ><el-button
        size="small"
        :disabled="!canOperate || !point"
        @click="manual('click', { x: point?.x, y: point?.y })"
        >点击选中点</el-button
      ><el-button
        size="small"
        :disabled="!canOperate || !swipe"
        @click="manual('swipe', { ...swipe, durationMs: 400 })"
        >执行滑动</el-button
      ><span v-if="active" class="helper">先暂停当前任务，再手动操作。</span>
    </div>
    <el-collapse v-if="frame" v-model="expandedPanels" class="inspect-collapse"
      ><el-collapse-item title="识别调试与素材截取" name="inspect"
        ><div class="inspect-details">
          <div v-if="rect" class="inline-form">
            <el-input v-model="assetName" placeholder="素材名称" /><el-button @click="crop"
              ><Icon name="crop" :size="15" />保存为素材</el-button
            >
          </div>
          <el-tabs v-model="inspectTab"
            ><el-tab-pane label="图片匹配" name="match"
              ><el-select
                v-model="assetIds"
                multiple
                filterable
                placeholder="选择要验证的素材"
                style="width: 100%"
                ><el-option
                  v-for="asset in app.assets"
                  :key="asset.id"
                  :label="asset.name"
                  :value="asset.id"
              /></el-select>
              <div class="match-asset-preview" aria-live="polite">
                <span class="tiny-label">已选素材预览</span>
                <div v-if="selectedAssets.length" class="match-asset-grid">
                  <div v-for="asset in selectedAssets" :key="asset.id" class="match-asset-card">
                    <div class="match-asset-image">
                      <img
                        v-if="assetImages[asset.id]"
                        :src="assetImages[asset.id]"
                        :alt="asset.name"
                      />
                      <span v-else class="helper">{{
                        previewLoading ? '加载中…' : '素材预览加载失败'
                      }}</span>
                    </div>
                    <strong>{{ asset.name }}</strong>
                    <span class="helper">{{ asset.width }} × {{ asset.height }}</span>
                  </div>
                </div>
                <p v-else class="helper">选择素材后，可在这里预览待匹配的图片。</p>
              </div>
                <el-form label-position="top" size="small">
                    <MatchOptions v-model:mode="matchMode" v-model:scales="scales" :allow-legacy="matchMode === 'legacy'" />
                    <el-form-item label="匹配阈值">
                        <el-input-number v-model="threshold" :min="0" :max="1" :step="0.01" controls-position="right" />
                    </el-form-item>
                </el-form></el-tab-pane
            ><el-tab-pane label="OCR 文字与数字" name="ocr"
              ><p class="helper">在屏幕上框选识别区域，未框选时识别整个屏幕。</p>
              <el-form label-position="top" size="small"
                ><div class="form-two">
                  <el-form-item label="数字解析"
                    ><el-switch v-model="numeric" active-text="同时解析数字" /></el-form-item
                  ><el-form-item label="最低识别置信度"
                    ><el-input-number
                      v-model="minConfidence"
                      :min="0"
                      :max="1"
                      :step="0.05"
                      controls-position="right"
                  /></el-form-item></div></el-form></el-tab-pane
          ></el-tabs>
          <div v-if="rect" class="actions">
            <span class="helper"
              >识别区域 {{ rect.x }}, {{ rect.y }}, {{ rect.width }}, {{ rect.height }}</span
            ><el-button
              size="small"
              link
              @click="
                rect = undefined;
                result = undefined;
              "
              >本次调试使用全屏</el-button
            >
          </div>
          <p v-if="inspectParams" class="helper">
            已带入当前节点参数。这里修改的调试参数仅用于本次验证；取点或框选会写入当前节点。
          </p>
          <p v-if="debugError" class="helper">{{ debugError }}</p>
          <el-button
            type="primary"
            plain
            :loading="inspecting"
            :disabled="busy || !!debugError || (inspectTab === 'match' && !assetIds.length)"
            @click="inspect"
            >执行{{ inspectTab === 'match' ? '匹配验证' : '文字识别' }}</el-button
          >
          <el-button
            v-if="
              inspectParams &&
              (['match', 'ocr', 'swipe'].includes(inspectKind || '') ||
                inspectParams.x !== undefined)
            "
            :loading="inspecting"
            :disabled="!frame || busy"
            @click="previewAdaptation"
            >预览当前节点跨设备适配（不发送操作）</el-button
          >
          <div v-if="result" class="inspection-result">
            <span class="tiny-label">识别 / 适配结果（绿色为当前设备位置）</span>
            <div v-if="result.found !== undefined">
                <b>{{ result.found ? '匹配成功' : result.reason === 'needsReview' ? '需复核'
                    : result.reason === 'ambiguous' ? '位置不唯一' : '未找到匹配' }}</b>
                · {{ result.support ? '综合分' : '分数' }} {{ result.score?.toFixed(4) }}
                <p v-if="scaleLabel(result)">{{ scaleLabel(result) }}
                    <span v-if="result.bounds"> · {{ result.originalWidth }} × {{ result.originalHeight }}
                        → {{ result.bounds.width }} × {{ result.bounds.height }}</span>
                </p>
                <p v-if="result.versionName">外观版本 · {{ result.versionName }}</p>
                <p v-if="result.support">原图 {{ result.pixelScore?.toFixed(4) }} · {{ result.support }}/16 块一致</p>
                <p v-if="result.reason === 'needsReview'">请在素材库使用「验证当前页」确认候选位置。</p>
            </div>
            <div v-if="result.text !== undefined">
              <b>{{ result.text || '未识别到文字' }}</b>
              <p>
                <template v-if="numeric">数值：{{ result.number ?? '无法解析' }} · </template
                >置信度：{{ result.confidence?.toFixed(3) }}
              </p>
            </div>
            <pre>{{ JSON.stringify(result, null, 2) }}</pre>
          </div>
        </div></el-collapse-item
      ><el-collapse-item title="Android 控件与文本输入" name="tree"
        ><div class="inspect-details">
          <el-button @click="uiTree">读取控件树</el-button>
          <div class="ui-tree-list">
            <button
              v-for="(node, index) in uiNodes"
              :key="index"
              class="ui-tree-node"
              @click="selectUi(node)"
            >
              <strong>{{
                node.text || node.contentDesc || node.resourceId || node.className
              }}</strong
              ><small>{{ node.resourceId }} · {{ node.bounds.x }},{{ node.bounds.y }}</small>
            </button>
          </div>
          <div v-if="interactive" class="inline-form">
            <el-input v-model="controlText" placeholder="ADB 基础字符文本" /><el-button
              :disabled="!canOperate || !controlText"
              @click="manual('text', { text: controlText })"
              >输入</el-button
            >
          </div>
        </div></el-collapse-item
      ></el-collapse
    >
  </div>
</template>
<style scoped>
.adaptation-overlay {
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  pointer-events: none;
  z-index: 2;
}
.match-asset-preview {
  margin: 12px 0;
  padding: 12px;
  border: 1px solid var(--el-border-color-light);
  border-radius: 8px;
}
.match-asset-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 12px;
  margin-top: 8px;
  max-height: 300px;
  overflow-y: auto;
}
.match-asset-card {
  display: flex;
  flex-direction: column;
  gap: 4px;
  min-width: 0;
}
.match-asset-card strong {
  overflow-wrap: anywhere;
}
.match-asset-image {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100px;
    padding: 8px;
    border-radius: 6px;
    background: repeating-conic-gradient(var(--app-canvas) 0% 25%, #fff 0% 50%) 0 0 / 12px 12px;
}
.match-asset-image img {
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}
</style>
