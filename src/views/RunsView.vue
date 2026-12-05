<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt } from '../store';
import { dateText, statusNames, activeStatus } from '../types';
import type { RunRecord, LogEntry } from '../types';
import Icon from '../components/Icon.vue';
const app = useAppStore(),
  filter = ref('all'),
  selected = ref<RunRecord>(),
  logs = ref<LogEntry[]>([]),
  drawer = ref(false),
  busy = ref(false),
  clearingLogs = ref(false),
  deleting = ref(false),
  branchFilter = ref('');
let logRequest = 0;
watch(
  () => app.runs,
  () => {
    if (selected.value)
      selected.value = app.runs.find((r) => r.id === selected.value?.id) || selected.value;
  },
  { deep: true },
);
const filtered = computed(() =>
  app.runs.filter((r) => filter.value === 'all' || r.status === filter.value),
);
async function refresh() {
  busy.value = true;
  const runs = await attempt(() => ipc<RunRecord[]>('list_runs'));
  if (runs) app.runs = runs;
  busy.value = false;
}
async function detail(run: RunRecord) {
  selected.value = run;
  branchFilter.value = '';
  drawer.value = true;
  const request = ++logRequest;
  logs.value = [];
  const result = await attempt(() => ipc<LogEntry[]>('get_run_logs', { runId: run.id }));
  if (request === logRequest) logs.value = result || [];
}
async function clearLogs() {
  if (!selected.value || clearingLogs.value) return;
  const runId = selected.value.id;
  clearingLogs.value = true;
  ++logRequest;
  try {
    await attempt(async () => {
      const deletedIds = new Set(await ipc<string[]>('clear_run_logs', { runId }));
      app.logs = app.logs.filter((log) => !deletedIds.has(log.id));
      if (selected.value?.id === runId) {
        logs.value = logs.value.filter((log) => !deletedIds.has(log.id));
        branchFilter.value = '';
      }
    }, '日志已清空');
  } finally {
    clearingLogs.value = false;
  }
}
async function control(run: RunRecord, action: string) {
  await attempt(() => ipc('control_run', { runId: run.id, action }));
}
async function deleteRecords(run?: RunRecord) {
  if (deleting.value) return;
  deleting.value = true;
  try {
    await attempt(
      async () => {
        await ElMessageBox.confirm(
          run
            ? `删除“${run.taskName}”的这条运行记录及其日志、截图？此操作无法撤销。`
            : '清空全部运行记录及其日志、截图？包含所有状态筛选下的记录，此操作无法撤销。',
          run ? '删除运行记录' : '清空记录',
          { type: 'warning', confirmButtonText: '确认删除', cancelButtonText: '取消' },
        );
        try {
          const ids = new Set(await ipc<string[]>('delete_runs', { runId: run?.id ?? null }));
          app.runs = app.runs.filter((record) => !ids.has(record.id));
          app.logs = app.logs.filter((log) => !ids.has(log.runId));
          if (selected.value && ids.has(selected.value.id)) {
            ++logRequest;
            drawer.value = false;
            selected.value = undefined;
            logs.value = [];
            branchFilter.value = '';
          }
        } finally {
          await refresh();
        }
      },
      run ? '运行记录已删除' : '运行记录已清空',
    );
  } finally {
    deleting.value = false;
  }
}
const allRunLogs = computed(() => {
  const combined = [...logs.value, ...app.logs.filter((l) => l.runId === selected.value?.id)];
  return [...new Map(combined.map((l) => [l.id, l])).values()];
});
const liveLogs = computed(() =>
  allRunLogs.value.filter((l) => !branchFilter.value || l.data?.branchId === branchFilter.value),
);
const logBranches = computed(() => [
  ...new Map(
    allRunLogs.value
      .filter((l) => l.data?.branchId)
      .map((l) => [l.data.branchId, { id: l.data.branchId, name: l.data.branchName || '主流程' }]),
  ).values(),
]);
</script>
<template>
  <header class="page-heading">
    <h1>运行记录</h1>
    <div class="actions">
      <el-button
        type="danger"
        plain
        :loading="deleting"
        :disabled="!app.runs.length || app.runs.some((run) => activeStatus(run.status))"
        title="清空全部记录；请先停止正在执行或排队的任务"
        @click="deleteRecords()"
        >清空记录</el-button
      >
      <el-button :loading="busy" :disabled="deleting" @click="refresh"
        ><Icon name="refresh" :size="16" />刷新记录</el-button
      >
    </div>
  </header>
  <div class="library-toolbar">
    <div class="filter-tabs" role="group" aria-label="运行状态">
      <button
        v-for="item in [
          { id: 'all', name: '全部记录' },
          { id: 'running', name: '运行中' },
          { id: 'paused', name: '已暂停' },
          { id: 'pausing', name: '暂停中' },
          { id: 'completed', name: '已完成' },
          { id: 'failed', name: '失败' },
        ]"
        :key="item.id"
        type="button"
        :class="{ active: filter === item.id }"
        :aria-pressed="filter === item.id"
        @click="filter = item.id"
      >
        {{ item.name }}
      </button>
    </div>
    <span class="helper">共 {{ filtered.length }} 条记录</span>
  </div>
  <section class="panel">
    <el-table
      :data="filtered"
      empty-text="暂无运行记录。运行一个任务后，记录会出现在这里。"
      @row-click="detail"
      class="runs-table"
      ><el-table-column label="任务名称" min-width="160"
        ><template #default="{ row }"
          ><div class="table-task">
            <span class="mini-task-icon"><Icon name="branch" :size="16" /></span
            ><strong :title="row.taskName">{{ row.taskName }}</strong>
          </div></template
        ></el-table-column
      ><el-table-column label="设备" min-width="130" show-overflow-tooltip
        ><template #default="{ row }">{{
          app.deviceName(row.deviceSerial)
        }}</template></el-table-column
      ><el-table-column label="状态" width="90"
        ><template #default="{ row }"
          ><span class="run-status" :class="row.status">{{
            statusNames[row.status] || row.status
          }}</span></template
        ></el-table-column
      ><el-table-column label="开始时间" width="164"
        ><template #default="{ row }">{{ dateText(row.startedAt) }}</template></el-table-column
      ><el-table-column label="执行步数" prop="steps" width="84" /><el-table-column
        label="操作"
        width="186"
        ><template #default="{ row }"
          ><div class="run-row-actions" @click.stop>
            <el-button
              v-if="activeStatus(row.status)"
              link
              type="primary"
              :disabled="row.status === 'pausing'"
              @click="control(row, row.status === 'paused' ? 'resume' : 'pause')"
              >{{ row.status === 'paused' ? '继续' : '暂停' }}</el-button
            ><el-button
              v-if="activeStatus(row.status)"
              link
              type="danger"
              @click="control(row, 'stop')"
              >停止</el-button
            ><el-button link @click="detail(row)">详情</el-button>
            <el-button
              link
              type="danger"
              :disabled="deleting || activeStatus(row.status)"
              @click="deleteRecords(row)"
              >删除</el-button
            >
          </div></template
        ></el-table-column
      ></el-table
    >
  </section>
  <el-drawer v-model="drawer" title="运行详情" size="650"
    ><template v-if="selected"
      ><div class="run-detail-title">
        <h2>{{ selected.taskName }}</h2>
        <span class="run-status" :class="selected.status">{{ statusNames[selected.status] }}</span>
      </div>
      <el-descriptions :column="1" border
        ><el-descriptions-item label="设备">{{ selected.deviceSerial }}</el-descriptions-item
        ><el-descriptions-item label="开始">{{ dateText(selected.startedAt) }}</el-descriptions-item
        ><el-descriptions-item label="结束">{{
          dateText(selected.finishedAt)
        }}</el-descriptions-item
        ><el-descriptions-item label="执行步数">{{ selected.steps }}</el-descriptions-item
        ><el-descriptions-item label="运行 ID">{{
          selected.id
        }}</el-descriptions-item></el-descriptions
      ><el-alert
        v-if="selected.error"
        type="error"
        :title="selected.error"
        :closable="false"
        style="margin: 16px 0"
      />
      <div v-if="selected.activities?.length" class="branch-summary">
        <p v-for="branch in selected.activities" :key="branch.id">
          {{ branch.name || '主流程' }} · {{ statusNames[branch.status] || branch.status }}
          <small>{{ branch.nodeId }}</small>
        </p>
      </div>
      <el-select
        v-model="branchFilter"
        clearable
        placeholder="全部分支日志"
        style="width: 100%; margin: 16px 0"
      >
        <el-option
          v-for="branch in logBranches"
          :key="branch.id"
          :value="branch.id"
          :label="branch.name || '主流程'"
        />
      </el-select>
      <div class="panel-title">
        <h3>节点日志</h3>
        <div>
          <el-button link :disabled="clearingLogs" @click="detail(selected)">刷新</el-button>
          <el-button link type="danger" :loading="clearingLogs" @click="clearLogs">
            清空日志
          </el-button>
        </div>
      </div>
      <div class="run-log-list">
        <div v-for="log in liveLogs" :key="log.id" :class="['run-log-item', log.level]">
          <div>
            <time>{{ dateText(log.at) }}</time
            ><span>{{ log.level }}</span>
          </div>
          <p>
            <strong v-if="log.data?.branchName">[{{ log.data.branchName }}] </strong
            >{{ log.message }}
          </p>
          <small v-if="log.nodeId">节点：{{ log.nodeId }}</small>
          <pre v-if="log.data">{{ JSON.stringify(log.data, null, 2) }}</pre>
        </div>
        <div v-if="!liveLogs.length" class="empty-state compact">暂无日志</div>
      </div>
      <el-button @click="attempt(() => ipc('open_data_dir'))"
        ><Icon name="folder" :size="16" />打开本地截图与日志目录</el-button
      ></template
    ></el-drawer
  >
</template>
