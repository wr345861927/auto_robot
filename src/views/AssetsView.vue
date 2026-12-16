<script setup lang="ts">
import { ref } from 'vue';
import { Channel } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessage, ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt, native } from '../store';
import { uid, type AssetDefinition } from '../types';
import { assetLabel, parentFolder } from '../assetLibrary';
import Icon from '../components/Icon.vue';
import AssetBrowser from '../components/AssetBrowser.vue';
import AssetFolderSelect from '../components/AssetFolderSelect.vue';
import Verification from '../components/verification/Verification.vue';
import MatchProfile from '../components/MatchProfile.vue';
import ScreenInspector from '../components/ScreenInspector.vue';

interface ImportProgress {
    imported: number;
    folders: number;
}
interface FolderResult extends ImportProgress {
    folderPath: string;
    ignored: number;
    failed: number;
    failures: string[];
}

const app = useAppStore();
const browser = ref<InstanceType<typeof AssetBrowser>>();
const folderPath = ref('');
const filtered = ref<AssetDefinition[]>([]);
const scopeName = ref('');
const captureDialog = ref(false);
const captureViewportMode = ref<'screen' | 'blackBars'>('screen');
const verificationAssetId = ref<string>();
const captureFolder = ref('');
const editing = ref<AssetDefinition>();
const selected = ref<AssetDefinition>();
const original = ref('');
const moving = ref<AssetDefinition>();
const destination = ref('');
const importing = ref(false);
const job = ref('');
const cancelling = ref(false);
const progress = ref<ImportProgress>({ imported: 0, folders: 0 });

function updateScope(rows: AssetDefinition[], label: string): void {
    filtered.value = rows;
    scopeName.value = label;
}
async function refreshFolder(path: string): Promise<void> {
    await app.refresh();
    browser.value?.navigate(path);
}
async function importAssets(directory: boolean): Promise<void> {
    if (!native) {
        ElMessage.info('请在桌面应用中选择要导入的本地文件或文件夹。');
        return;
    }
    const parent = folderPath.value;
    importing.value = true;
    try {
        await attempt(async () => {
            const paths = await open(directory ? {
                directory: true,
                multiple: false,
                title: '复制文件夹及其中的图片到「' + (parent || '根目录') + '」',
            } : {
                multiple: true,
                filters: [{ name: '图片', extensions: ['png', 'jpg', 'jpeg', 'webp'] }],
            });
            if (!paths) {
                return;
            }
            if (directory && typeof paths === 'string') {
                await importFolder(paths, parent);
                return;
            }
            let count = 0;
            try {
                for (const path of typeof paths === 'string' ? [paths] : paths) {
                    await ipc('import_asset', { path, folderPath: parent });
                    count++;
                }
            } finally {
                if (count) {
                    await refreshFolder(parent);
                }
            }
            ElMessage.success('已导入 ' + count + ' 张图片');
        });
    } finally {
        importing.value = false;
    }
}
async function importFolder(path: string, parent: string): Promise<void> {
    const channel = new Channel<ImportProgress>();
    channel.onmessage = update => {
        progress.value = update;
    };
    progress.value = { imported: 0, folders: 0 };
    job.value = uid();
    cancelling.value = false;
    let result: FolderResult;
    try {
        result = await ipc<FolderResult>('import_asset_folder', {
            path, folderPath: parent, jobId: job.value, progress: channel,
        });
    } catch (error) {
        if (String(error) === '已取消导入文件夹') {
            ElMessage.info('已取消导入，本次副本已清理');
            return;
        }
        throw error;
    } finally {
        job.value = '';
    }
    await refreshFolder(result.folderPath);
    const summary = `已添加「${result.folderPath}」，共 ${result.folders} 个文件夹、${result.imported} 张图片`;
    const ignored = result.ignored ? `，跳过 ${result.ignored} 个非图片或链接` : '';
    if (result.failed) {
        const details = [summary + ignored, `${result.failed} 项读取失败（最多显示 5 项）`, ...result.failures];
        await ElMessageBox.alert(details.join('\n'), '文件夹导入完成', {
            type: 'warning',
            customClass: 'asset-import-result',
        });
    } else {
        ElMessage.success(summary + ignored);
    }
}
async function cancelImport(): Promise<void> {
    cancelling.value = true;
    await attempt(() => ipc('cancel_asset_import', { jobId: job.value }));
}
async function createFolder(): Promise<void> {
    const parent = folderPath.value;
    await attempt(async () => {
        const { value } = await ElMessageBox.prompt('保存位置 · ' + (parent || '根目录'), '新建文件夹', {
            inputPlaceholder: '文件夹名称',
            inputValidator: name => !!name?.trim() || '请输入文件夹名称',
            confirmButtonText: '新建',
        });
        const path = await ipc<string>('create_asset_folder', { folderPath: parent, name: value });
        await refreshFolder(path);
    });
}
async function deleteFolder(path: string): Promise<void> {
    await attempt(async () => {
        await ElMessageBox.confirm('删除库内空文件夹「' + path + '」？原始文件夹会保留。', '删除空文件夹', {
            type: 'warning',
        });
        await ipc('delete_asset_folder', { folderPath: path });
        await refreshFolder(parentFolder(path));
    });
}
function openMove(asset: AssetDefinition): void {
    moving.value = asset;
    destination.value = asset.folderPath || '';
}
async function moveAsset(): Promise<void> {
    await attempt(async () => {
        await ipc('move_asset', { id: moving.value?.id, folderPath: destination.value });
        moving.value = undefined;
        await app.refresh();
        ElMessage.success('已移至「' + (destination.value || '根目录') + '」');
    });
}
function openCapture(asset?: AssetDefinition): void {
    verificationAssetId.value = asset?.id;
    captureFolder.value = asset ? asset.folderPath || '' : folderPath.value;
    captureViewportMode.value = asset?.referenceViewport ? 'blackBars' : 'screen';
    selected.value = undefined;
    captureDialog.value = true;
}
async function preview(asset: AssetDefinition): Promise<void> {
    const image = await attempt(() => ipc<string>('asset_image', { id: asset.id }));
    if (image) {
        original.value = image;
        selected.value = asset;
    }
}
async function remove(asset: AssetDefinition): Promise<void> {
    await attempt(async () => {
        await ElMessageBox.confirm(
            '删除库内素材「' + assetLabel(asset) + '」？不会删除导入前的原文件。',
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
            <el-button :disabled="importing" @click="importAssets(false)">
                <Icon name="upload" :size="16" />导入图片
            </el-button>
            <el-button :disabled="importing" title="复制本地图片及子目录到当前目录" @click="importAssets(true)">
                <Icon name="folder" :size="16" />添加文件夹
            </el-button>
            <el-button @click="openCapture()">
                <Icon name="crop" :size="16" />从屏幕截取
            </el-button>
            <Verification :filtered="filtered" :scope-name="scopeName" />
        </div>
    </header>
    <AssetBrowser ref="browser" v-model:folder-path="folderPath" :assets="app.assets"
        :folders="app.assetFolders" @scope="updateScope" @choose="preview"
        @create-folder="createFolder" @delete-folder="deleteFolder">
        <template #actions="{ asset }">
            <button type="button" class="icon-button" :aria-label="'移动素材 ' + asset.name"
                title="移动到文件夹" @click="openMove(asset)">
                <Icon name="folder" :size="17" />
            </button>
            <button type="button" class="icon-button" :aria-label="'匹配设置 ' + asset.name"
                title="匹配设置 · 蒙版和外观版本" @click="editing = asset">
                <Icon name="settings" :size="17" />
            </button>
            <button type="button" class="icon-button asset-delete" :aria-label="'删除素材 ' + asset.name"
                title="删除素材" @click="remove(asset)">
                <Icon name="trash" :size="16" />
            </button>
        </template>
    </AssetBrowser>
    <div class="hint-panel">
        <Icon name="info" />
        <div>
            <b>添加文件夹会复制图片，保留目录层级</b>
            <p>支持 PNG、JPG、JPEG 和 WebP。原文件的后续修改不会同步。导入后可用「验证当前页」或「自动验证」完成校准。</p>
        </div>
    </div>
    <el-dialog :model-value="!!job" title="正在复制文件夹" width="420" align-center
        :show-close="false" :close-on-click-modal="false" :close-on-press-escape="false">
        <p role="status">已扫描 {{ progress.folders }} 个文件夹，已复制 {{ progress.imported }} 张图片。</p>
        <template #footer>
            <el-button :loading="cancelling" @click="cancelImport">取消导入</el-button>
        </template>
    </el-dialog>
    <el-dialog :model-value="!!moving" width="450" title="移动素材" align-center @close="moving = undefined">
        <p class="asset-location">{{ moving && assetLabel(moving) }}</p>
        <AssetFolderSelect v-model="destination" />
        <p class="helper">关联任务和校准记录会保留。</p>
        <template #footer>
            <el-button @click="moving = undefined">取消</el-button>
            <el-button type="primary" :disabled="destination === (moving?.folderPath || '')" @click="moveAsset">
                移动到此目录
            </el-button>
        </template>
    </el-dialog>
    <MatchProfile v-if="editing" :asset="editing" @close="editing = undefined" />
    <el-dialog v-model="captureDialog" title="截取素材与匹配验证" width="780" destroy-on-close>
        <div class="inspector-dialog-header">
            <el-select v-model="app.selectedSerial" placeholder="选择设备">
                <el-option v-for="device in app.connected" :key="device.serial"
                    :value="device.serial" :label="app.deviceName(device.serial)" />
            </el-select>
            <span class="helper">选择“框选”拖出区域，然后展开“识别调试与素材截取”。</span>
        </div>
        <el-form label-position="top">
            <el-form-item label="素材原始画面的显示区域">
                <el-select v-model="captureViewportMode">
                    <el-option value="screen" label="整个屏幕" />
                    <el-option value="blackBars" label="排除边缘纯黑条" />
                </el-select>
                <p class="helper">黑边模式会随新截取的素材记录其原始内容区域。已有素材缺少此记录时，请在制作设备重新截取。</p>
            </el-form-item>
        </el-form>
        <ScreenInspector :serial="app.selectedSerial" :viewport-mode="captureViewportMode"
            :initial-asset-id="verificationAssetId" :initial-folder="captureFolder" />
    </el-dialog>
    <el-dialog :model-value="!!selected" :title="selected?.name" width="650" @close="selected = undefined"
        @closed="original = ''">
        <div class="asset-preview">
            <img v-if="selected" :src="original" :alt="selected.name" />
        </div>
        <p class="asset-location">库内位置 · {{ selected?.folderPath || '根目录' }}</p>
        <p class="helper asset-location">{{ selected?.path }}</p>
        <template #footer>
            <el-button type="primary" @click="openCapture(selected)">在设备上验证</el-button>
        </template>
    </el-dialog>
</template>

<style scoped>
.asset-location {
    overflow-wrap: anywhere;
}
:global(.asset-import-result .el-message-box__message) {
    white-space: pre-line;
    overflow-wrap: anywhere;
}
@media (max-width: 1200px) {
    .page-heading .el-button {
        padding-inline: 10px;
    }
}
</style>
