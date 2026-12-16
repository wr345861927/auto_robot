<script setup lang="ts">
import { computed, ref } from 'vue';
import { Channel } from '@tauri-apps/api/core';
import { open } from '@tauri-apps/plugin-dialog';
import { ElMessage, ElMessageBox } from 'element-plus';
import { attempt, ipc, native, useAppStore } from '../store';
import Icon from './Icon.vue';

interface MigrationProgress {
    phase: 'database' | 'files' | 'verify' | 'commit';
    files?: number;
}

interface MigrationResult {
    dataDir: string;
    warning: string | null;
}

const app = useAppStore();
const visible = ref(false);
const picking = ref(false);
const cancelling = ref(false);
const destination = ref<string | null>(null);
const progress = ref<MigrationProgress>();
const atDefault = computed(() => app.dataDir === app.defaultDataDir);
const unavailable = computed(() =>
    !native || !app.dataDir || !app.defaultDataDir || picking.value || app.migratingData || app.running.length > 0,
);
const status = computed(() => {
    if (progress.value?.phase === 'commit') {
        return '正在切换目录并清理原文件…';
    }
    if (cancelling.value) {
        return '正在取消迁移并清理临时副本…';
    }
    if (progress.value?.phase === 'files') {
        return '正在迁移素材、截图和运行快照，已复制 ' + progress.value.files + ' 个文件';
    }
    if (progress.value?.phase === 'verify') {
        return '正在核对数据库和 ' + progress.value.files + ' 个文件…';
    }
    return '正在备份并校验数据库…';
});

async function chooseDirectory(restore: boolean): Promise<void> {
    if (unavailable.value) {
        return;
    }
    picking.value = true;
    try {
        await attempt(async () => {
            const path = restore ? null : await open({
                directory: true,
                multiple: false,
                title: '选择空文件夹作为应用数据目录',
            });
            if (!restore && !path) {
                return;
            }
            if (path === app.dataDir) {
                ElMessage.info('所选文件夹已经是当前数据目录');
                return;
            }
            destination.value = path;
            visible.value = true;
        });
    } finally {
        picking.value = false;
    }
}

async function cancelMigration(): Promise<void> {
    cancelling.value = true;
    try {
        await ipc('cancel_data_migration');
    } catch (error) {
        cancelling.value = false;
        ElMessage.error(String(error));
    }
}

async function migrate(): Promise<void> {
    if (unavailable.value) {
        return;
    }
    app.migratingData = true;
    progress.value = undefined;
    const channel = new Channel<MigrationProgress>();
    channel.onmessage = update => {
        progress.value = update;
    };
    try {
        const result = await ipc<MigrationResult>('change_data_dir', {
            path: destination.value,
            progress: channel,
        });
        app.dataDir = result.dataDir;
        app.logs = [];
        visible.value = false;
        if (result.warning) {
            await ElMessageBox.alert(result.warning, '数据已迁移', { type: 'warning' }).catch(() => undefined);
        } else {
            ElMessage.success(destination.value ? '数据已迁移，新目录已生效' : '数据已迁回默认目录');
        }
        await attempt(() => app.refresh());
    } catch (error) {
        visible.value = false;
        if (String(error).startsWith('已取消迁移')) {
            ElMessage.info(String(error));
        } else {
            ElMessage.error(String(error));
        }
    } finally {
        app.migratingData = false;
        cancelling.value = false;
    }
}
</script>

<template>
    <div class="setting-row directory-row">
        <div>
            <div class="directory-title">
                <b>应用数据目录</b>
                <el-tag v-if="app.dataDir" size="small" :type="atDefault ? 'info' : 'success'">
                    {{ atDefault ? '默认' : '自定义' }}
                </el-tag>
            </div>
            <p class="data-directory">{{ app.dataDir || '在桌面应用中查看和更改保存位置' }}</p>
            <p v-if="app.dataDirFromEnvironment">默认目录由环境变量 AUTO_ROBOT_DATA_DIR 指定。</p>
            <p v-if="app.running.length" class="busy-hint">请先停止所有任务，再迁移数据。</p>
            <p v-else-if="native">更改或恢复目录时会自动迁移已保存的数据。</p>
        </div>
        <div class="actions">
            <el-button :disabled="!native || !app.dataDir || app.migratingData" @click="attempt(() => ipc('open_data_dir'))">
                <Icon name="folder" :size="16" />打开目录
            </el-button>
            <el-button type="primary" plain :disabled="unavailable" @click="chooseDirectory(false)">
                更改目录
            </el-button>
            <el-button :disabled="unavailable || atDefault" @click="chooseDirectory(true)">
                恢复默认目录
            </el-button>
        </div>
    </div>
    <el-dialog
        v-model="visible"
        :title="destination ? '更改应用数据目录' : '恢复默认目录'"
        width="520"
        align-center
        append-to-body
        :show-close="!app.migratingData"
        :close-on-click-modal="false"
        :close-on-press-escape="!app.migratingData"
    >
        <dl class="migration-paths">
            <dt>当前目录</dt>
            <dd>{{ app.dataDir }}</dd>
            <dt>目标目录</dt>
            <dd>{{ destination || app.defaultDataDir }}</dd>
        </dl>
        <div v-if="app.migratingData" role="status">
            <p>{{ status }}</p>
            <el-progress :percentage="100" indeterminate :show-text="false" />
        </div>
        <p v-else-if="app.running.length" class="busy-hint">有任务正在运行或排队，请先停止任务。</p>
        <p v-else class="migration-note">
            确认后将自动迁移任务、设置、素材、截图和运行记录。校验通过后立即切换目录并清理原文件。
            迁移期间暂停触发计划任务，请勿断开磁盘。
        </p>
        <template #footer>
            <el-button
                v-if="app.migratingData"
                :disabled="!progress || progress.phase === 'commit'"
                :loading="cancelling"
                @click="cancelMigration"
            >
                取消迁移
            </el-button>
            <template v-else>
                <el-button @click="visible = false">取消</el-button>
                <el-button type="primary" :disabled="unavailable" @click="migrate">确认并迁移</el-button>
            </template>
        </template>
    </el-dialog>
</template>

<style scoped>
.directory-row {
    flex-wrap: wrap;
}
.directory-row > :first-child {
    flex: 1 1 230px;
}
.directory-title {
    display: flex;
    align-items: center;
    gap: 8px;
}
.directory-row .actions {
    flex-wrap: wrap;
}
.directory-row .busy-hint,
.busy-hint {
    color: var(--app-warn);
}
.migration-paths {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    gap: 10px 16px;
    margin: 0 0 16px;
    padding: 14px;
    border-radius: 8px;
    background: var(--app-tint);
}
.migration-paths dd {
    margin: 0;
    color: var(--app-ink);
    overflow-wrap: anywhere;
}
.migration-note {
    margin: 0;
    line-height: 1.7;
}
</style>
