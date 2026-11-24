<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt } from '../store';
import type { AssetDefinition } from '../types';
import Icon from '../components/Icon.vue';
import ScreenInspector from '../components/ScreenInspector.vue';
const app = useAppStore(),
  search = ref(''),
  filter = ref('all'),
  images = ref<Record<string, string>>({}),
  captureDialog = ref(false),
  captureViewportMode = ref<'screen' | 'blackBars'>('screen'),
  verificationAssetId = ref<string>(),
  selected = ref<AssetDefinition>(),
  preview = ref(false);
const filtered = computed(() =>
  app.assets.filter(
    (a) =>
      (filter.value === 'all' || (filter.value === 'ready') === a.calibrated) &&
      a.name.includes(search.value),
  ),
);
watch(
  () => app.assets,
  async (assets) => {
    for (const asset of assets) {
      if (!images.value[asset.id]) {
        const image = await attempt(() => ipc<string>('asset_image', { id: asset.id }));
        if (image) images.value[asset.id] = image;
      }
    }
  },
  { immediate: true },
);
async function importAssets() {
  await attempt(async () => {
    const paths = await open({
      multiple: true,
      filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
    });
    if (paths) {
      for (const path of typeof paths === 'string' ? [paths] : paths)
        await ipc('import_asset', { path });
      await app.refresh();
    }
  });
}
function openCapture(assetId?: string) {
  verificationAssetId.value = assetId;
  captureViewportMode.value = app.assets.find((asset) => asset.id === assetId)?.referenceViewport
    ? 'blackBars'
    : 'screen';
  preview.value = false;
  captureDialog.value = true;
}
async function remove(asset: AssetDefinition) {
  await attempt(async () => {
    await ElMessageBox.confirm(
      `删除素材“${asset.name}”？正在引用它的流程将无法匹配。`,
      '删除素材',
      { type: 'warning' },
    );
    await ipc('delete_asset', { id: asset.id });
    await app.refresh();
  });
}
</script>
<template>
  <div class="page-heading">
    <div>
      <div class="eyebrow">VISUAL ASSET LIBRARY</div>
      <h1>素材库</h1>
      <p>管理图片模板，在真实设备上验证识别效果。</p>
    </div>
    <div class="actions">
      <el-button @click="importAssets"><Icon name="upload" :size="16" />导入图片</el-button
      ><el-button type="primary" @click="openCapture()"
        ><Icon name="crop" :size="16" />从屏幕截取</el-button
      >
    </div>
  </div>
  <div class="library-toolbar">
    <div class="filter-tabs">
      <button :class="{ active: filter === 'all' }" @click="filter = 'all'">
        全部 {{ app.assets.length }}</button
      ><button :class="{ active: filter === 'ready' }" @click="filter = 'ready'">
        已校准 {{ app.assets.filter((a) => a.calibrated).length }}</button
      ><button :class="{ active: filter === 'pending' }" @click="filter = 'pending'">
        待校准 {{ app.assets.filter((a) => !a.calibrated).length }}
      </button>
    </div>
    <el-input v-model="search" placeholder="搜索素材名称…" clearable class="search-input"
      ><template #prefix><Icon name="search" :size="16" /></template
    ></el-input>
  </div>
  <div class="asset-grid">
    <article v-for="asset in filtered" :key="asset.id" class="asset-card">
      <button
        class="asset-image"
        @click="
          selected = asset;
          preview = true;
        "
      >
        <img v-if="images[asset.id]" :src="images[asset.id]" :alt="asset.name" /><Icon
          v-else
          name="image"
          :size="35"
        /><span class="asset-dimensions">{{ asset.width }} × {{ asset.height }}</span>
      </button>
      <div class="asset-info">
        <strong>{{ asset.name }}</strong>
        <div>
          <span class="asset-status" :class="asset.calibrated ? 'ready' : 'pending'"
            ><span class="status-dot" :class="asset.calibrated ? 'good' : 'warning'" />{{
              asset.calibrated
                ? `${asset.importedAt ? '来自任务包 · 参考' : '已验证 · '}${asset.referenceWidth}×${asset.referenceHeight}`
                : '待校准'
            }}</span
          ><button class="icon-button" aria-label="删除素材" @click="remove(asset)">
            <Icon name="trash" :size="15" />
          </button>
        </div>
      </div>
    </article>
  </div>
  <div v-if="!filtered.length" class="panel empty-state large">
    <div class="empty-illustration"><Icon name="image" :size="46" /></div>
    <h3>给自动化一双眼睛</h3>
    <p>从设备截图中截取按钮，或导入现有图片作为匹配模板。</p>
    <el-button type="primary" plain @click="openCapture()">截取第一张素材</el-button>
  </div>
  <div class="hint-panel">
    <Icon name="target" />
    <div>
      <b>先验证，再运行</b>
      <p>
        截取图片后，在截图调试中执行匹配验证。成功后会记录设备分辨率，旧素材不会被自动推测校准尺寸。任务包导入的素材沿用导出方校准，运行时按素材参考尺寸自动匹配；跨设备验证不会改写原始尺寸基准。
      </p>
    </div>
  </div>
  <el-dialog v-model="captureDialog" title="截取素材与匹配验证" width="780" destroy-on-close
    ><div class="inspector-dialog-header">
      <el-select v-model="app.selectedSerial" placeholder="选择设备"
        ><el-option
          v-for="device in app.connected"
          :key="device.serial"
          :value="device.serial"
          :label="app.deviceName(device.serial)" /></el-select
      ><span class="helper">选择“框选”拖出区域，然后展开“识别调试与素材截取”。</span>
    </div>
    <el-form label-position="top">
      <el-form-item label="素材原始画面的显示区域">
        <el-select v-model="captureViewportMode">
          <el-option value="screen" label="整个屏幕" />
          <el-option value="blackBars" label="排除边缘纯黑条" />
        </el-select>
        <p class="helper">
          黑边模式会随新截取的素材记录其原始内容区域；已有素材缺少此记录时，请在制作设备重新截取。
        </p>
      </el-form-item>
    </el-form>
    <ScreenInspector
      :serial="app.selectedSerial"
      :viewport-mode="captureViewportMode"
      :initial-asset-id="verificationAssetId" /></el-dialog
  ><el-dialog v-model="preview" :title="selected?.name" width="650"
    ><div class="asset-preview">
      <img v-if="selected" :src="images[selected.id]" :alt="selected.name" />
    </div>
    <p class="helper">{{ selected?.path }}</p>
    <template #footer
      ><el-button type="primary" @click="openCapture(selected?.id)"
        >在设备上验证</el-button
      ></template
    ></el-dialog
  >
</template>
