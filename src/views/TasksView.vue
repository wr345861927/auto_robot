<script setup lang="ts">
import { computed, ref } from 'vue';
import { ElMessageBox } from 'element-plus';
import { open, save } from '@tauri-apps/plugin-dialog';
import { useAppStore, ipc, attempt, native } from '../store';
import { clone, newTask, uid, dateText } from '../types';
import type { TaskDefinition } from '../types';
import Icon from '../components/Icon.vue';
import RunLauncher from '../components/RunLauncher.vue';
import SchedulesPanel from '../components/SchedulesPanel.vue';
const app = useAppStore(),
  category = ref('all'),
  search = ref(''),
  tab = ref('tasks');
const filtered = computed(() =>
  app.tasks.filter(
    (t) =>
      (category.value === 'all' || t.category === category.value) &&
      `${t.name} ${t.description}`.toLowerCase().includes(search.value.toLowerCase()),
  ),
);
function create() {
  app.editTask(newTask());
}
function duplicate(task: TaskDefinition) {
  const copy = clone(task);
  copy.id = uid();
  copy.name += ' · 副本';
  app.editTask(copy);
}
async function remove(task: TaskDefinition) {
  await attempt(async () => {
    await ElMessageBox.confirm(`删除“${task.name}”？引用它的任务或计划需要同步调整。`, '删除任务', {
      type: 'warning',
    });
    if (native) await ipc('delete_task', { id: task.id });
    app.tasks = app.tasks.filter((t) => t.id !== task.id);
  });
}
async function importBundle() {
  await attempt(async () => {
    const path = await open({
      multiple: false,
      filters: [{ name: '任务包', extensions: ['zip'] }],
    });
    if (typeof path === 'string') {
      await ipc('import_task', { path });
      await app.refresh();
    }
  }, '任务包已导入（不会自动运行）');
}
async function exportBundle(task: TaskDefinition) {
  await attempt(async () => {
    const path = await save({
      defaultPath: `${task.name}.zip`,
      filters: [{ name: '任务包', extensions: ['zip'] }],
    });
    if (path) await ipc('export_task', { taskId: task.id, path });
  });
}
</script>
<template>
  <div class="page-heading">
    <div>
      <div class="eyebrow">AUTOMATION LIBRARY</div>
      <h1>任务库</h1>
      <p>从可复用的流程开始，把每一次重复变成自动化。</p>
    </div>
    <div class="actions">
      <el-button @click="importBundle"><Icon name="upload" :size="16" />导入任务包</el-button
      ><el-button type="primary" @click="create"><Icon name="plus" :size="17" />创建任务</el-button>
    </div>
  </div>
  <el-tabs v-model="tab" class="page-tabs"
    ><el-tab-pane label="全部任务" name="tasks" /><el-tab-pane
      label="定时计划"
      name="schedules" /></el-tabs
  ><template v-if="tab === 'tasks'"
    ><div class="library-toolbar">
      <div class="filter-tabs">
        <button
          v-for="item in [
            { id: 'all', label: '全部' },
            { id: 'game', label: '游戏模板' },
            { id: 'general', label: '通用任务' },
            { id: 'subflow', label: '子流程' },
          ]"
          :key="item.id"
          :class="{ active: category === item.id }"
          @click="category = item.id"
        >
          {{ item.label }}
        </button>
      </div>
      <el-input v-model="search" placeholder="搜索任务…" clearable class="search-input"
        ><template #prefix><Icon name="search" :size="16" /></template
      ></el-input>
    </div>
    <div class="task-grid">
      <article v-for="task in filtered" :key="task.id" class="task-card">
        <div class="task-card-head">
          <div class="task-icon" :class="task.category">
            <Icon
              :name="
                task.category === 'game'
                  ? 'bolt'
                  : task.category === 'subflow'
                    ? 'layers'
                    : 'branch'
              "
              :size="24"
            />
          </div>
          <span class="category-tag">{{
            { game: '游戏模板', general: '通用任务', subflow: '子流程' }[task.category]
          }}</span
          ><el-dropdown
            trigger="click"
            @command="
              (cmd: string) =>
                cmd === 'copy'
                  ? duplicate(task)
                  : cmd === 'export'
                    ? exportBundle(task)
                    : remove(task)
            "
            ><button class="icon-button" aria-label="更多任务操作">···</button
            ><template #dropdown
              ><el-dropdown-menu
                ><el-dropdown-item command="copy">复制任务</el-dropdown-item
                ><el-dropdown-item command="export">导出任务包</el-dropdown-item
                ><el-dropdown-item command="delete" divided
                  >删除任务</el-dropdown-item
                ></el-dropdown-menu
              ></template
            ></el-dropdown
          >
        </div>
        <h3>{{ task.name }}</h3>
        <p class="task-description">
          {{ task.description || '自定义自动化工作流，按你的需求自由编排。' }}
        </p>
        <div class="task-meta">
          <span><Icon name="branch" :size="13" />{{ task.nodes.length }} 个节点</span
          ><span v-if="task.category === 'game' && !task.calibration" class="calibration-warning"
            >待校准</span
          ><span v-else>{{ dateText(task.updatedAt).split(' ')[0] }}</span>
        </div>
        <div class="task-card-footer">
          <el-button @click="app.editTask(task)"
            >编辑流程 <Icon name="arrow" :size="14" /></el-button
          ><RunLauncher :task="task" />
        </div>
      </article>
      <button class="create-task-card" @click="create">
        <span><Icon name="plus" :size="26" /></span><strong>创建自定义任务</strong>
        <p>连接节点，构建你的自动化流程</p>
      </button>
    </div>
    <div v-if="!filtered.length && app.tasks.length" class="empty-state">
      <Icon name="search" :size="35" />
      <h3>没有找到匹配任务</h3>
      <p>尝试其他关键词或分类。</p>
    </div>
    <div class="hint-panel">
      <Icon name="info" />
      <div>
        <b>任务包包含完整流程和引用素材</b>
        <p>导入后的游戏素材需先在目标设备上校准。任务由本机执行，无需后端服务。</p>
      </div>
    </div></template
  ><SchedulesPanel v-else />
</template>
