<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt } from '../store';
import type { AssetDefinition } from '../types';
import Icon from '../components/Icon.vue';
import Verification from '../components/verification/Verification.vue';
import MatchProfile from '../components/MatchProfile.vue';
import ScreenInspector from '../components/ScreenInspector.vue';
const app = useAppStore(),
  search = ref(''),
  filter = ref('all'),
  images = ref<Record<string, string>>({}),
  captureDialog = ref(false),
  captureViewportMode = ref<'screen' | 'blackBars'>('screen'),
  verificationAssetId = ref<string>(),
  editing = ref<AssetDefinition>(),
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
    <header class="page-heading">
        <h1>素材库</h1>
        <div class="actions">
            <el-button @click="importAssets">
                <Icon name="upload" :size="16" />导入图片
            </el-button>
            <el-button @click="openCapture()">
                <Icon name="crop" :size="16" />从屏幕截取
            </el-button>
            <Verification :images="images" :filtered="filtered" />
        </div>
    </header>
    <div class="library-toolbar">
        <div class="filter-tabs" role="group" aria-label="素材校准状态">
            <button
                type="button"
                :class="{ active: filter === 'all' }"
                :aria-pressed="filter === 'all'"
                @click="filter = 'all'"
            >
                全部 {{ app.assets.length }}
            </button>
            <button
                type="button"
                :class="{ active: filter === 'ready' }"
                :aria-pressed="filter === 'ready'"
                @click="filter = 'ready'"
            >
                已校准 {{ app.assets.filter((a) => a.calibrated).length }}
            </button>
            <button
                type="button"
                :class="{ active: filter === 'pending' }"
                :aria-pressed="filter === 'pending'"
                @click="filter = 'pending'"
            >
                待校准 {{ app.assets.filter((a) => !a.calibrated).length }}
            </button>
        </div>
        <el-input
            v-model="search"
            aria-label="搜索素材名称"
            placeholder="搜索素材名称…"
            clearable
            class="search-input"
        >
            <template #prefix><Icon name="search" :size="16" /></template>
        </el-input>
    </div>
    <section class="panel">
        <table v-if="filtered.length" class="library-table asset-list" aria-label="素材列表">
            <colgroup>
                <col />
                <col class="asset-col-dimensions" />
                <col class="asset-col-status" />
                <col class="asset-col-actions" />
            </colgroup>
            <thead>
                <tr>
                    <th scope="col">素材</th>
                    <th scope="col">图片尺寸</th>
                    <th scope="col">校准状态</th>
                    <th scope="col">操作</th>
                </tr>
            </thead>
            <tbody>
                <tr v-for="asset in filtered" :key="asset.id">
                    <th scope="row">
                        <button
                            type="button"
                            class="asset-identity"
                            :title="asset.name"
                            :aria-label="`预览素材 ${asset.name}`"
                            @click="
                                selected = asset;
                                preview = true;
                            "
                        >
                            <span class="asset-thumbnail">
                                <img v-if="images[asset.id]" :src="images[asset.id]" alt="" />
                                <Icon v-else name="image" :size="20" />
                            </span>
                            <strong>{{ asset.name }}</strong>
                        </button>
                    </th>
                    <td class="asset-dimensions">
                        {{ asset.width }} × {{ asset.height }}
                        <small v-if="asset.versionIds?.length || asset.learnedMask || asset.manualMask?.includes('0')" class="asset-reference">
                            {{ [asset.versionIds?.length ? (asset.versionIds.length + 1) + ' 个外观' : '',
                                asset.learnedMask || asset.manualMask?.includes('0') ? '有蒙版' : ''].filter(Boolean).join(' · ') }}
                        </small>
                    </td>
                    <td>
                        <span class="asset-status" :class="asset.calibrated ? 'ready' : 'pending'">
                            <span class="status-dot" :class="asset.calibrated ? 'good' : 'warning'" />
                            {{ asset.calibrated ? (asset.importedAt ? '来自任务包' : '已验证') : '待校准' }}
                        </span>
                        <small
                            v-if="asset.calibrated && asset.referenceWidth && asset.referenceHeight"
                            class="asset-reference"
                        >
                            参考尺寸 {{ Math.round(asset.referenceWidth) }} × {{ Math.round(asset.referenceHeight) }}
                        </small>
                    </td>
                    <td>
                        <button type="button" class="icon-button" :aria-label="'匹配设置 ' + asset.name"
                            title="匹配设置 · 蒙版和外观版本" @click="editing = asset">
                            <Icon name="settings" :size="17" />
                        </button>
                        <button
                            type="button"
                            class="icon-button asset-delete"
                            :aria-label="`删除素材 ${asset.name}`"
                            title="删除素材"
                            @click="remove(asset)"
                        >
                            <Icon name="trash" :size="16" />
                        </button>
                    </td>
                </tr>
            </tbody>
        </table>
        <div v-else class="library-empty" role="status">
            <Icon name="image" :size="24" />
            <div>
                <strong>{{ app.assets.length ? '没有找到匹配素材' : '还没有素材' }}</strong>
                <p>{{ app.assets.length ? '尝试其他关键词或分类。' : '可导入图片，或从已连接设备的屏幕截取。' }}</p>
            </div>
        </div>
    </section>
    <MatchProfile v-if="editing" :asset="editing" :images="images" @close="editing = undefined" />
  <div class="hint-panel">
    <Icon name="target" />
    <div>
      <b>先验证，再运行</b>
      <p>
        用「验证当前页」检查一张截图，或用「自动验证」连续采集。通过齿轮设置可忽略动态区域，关联已验证的其他外观。每个版本独立验证，分块匹配需人工复核。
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
