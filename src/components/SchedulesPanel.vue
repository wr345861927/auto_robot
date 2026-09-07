<script setup lang="ts">
import { ref } from 'vue';
import { useAppStore, ipc, attempt } from '../store';
import { uid, clone, dateText } from '../types';
import type { ScheduleDefinition } from '../types';
import Icon from './Icon.vue';
const app = useAppStore(),
  visible = ref(false),
  busy = ref(false),
  draft = ref<ScheduleDefinition>();
function edit(schedule?: ScheduleDefinition) {
  draft.value = schedule
    ? clone(schedule)
    : {
        id: uid(),
        name: '新计划',
        taskId: app.tasks[0]?.id || '',
        deviceSerial: app.selectedSerial,
        enabled: true,
        kind: 'daily',
        time: '09:00',
        weekdays: [1, 2, 3, 4, 5],
        intervalMinutes: 60,
      };
  visible.value = true;
}
async function saveSchedule() {
  if (!draft.value) return;
  busy.value = true;
  await attempt(async () => {
    await ipc('save_schedule', { schedule: draft.value });
    await app.refresh();
    visible.value = false;
  }, '计划已保存');
  busy.value = false;
}
async function remove(id: string) {
  await attempt(async () => {
    await ipc('delete_schedule', { id });
    await app.refresh();
  });
}
async function toggle(schedule: ScheduleDefinition) {
  await attempt(async () => {
    await ipc('save_schedule', { schedule: { ...schedule, enabled: !schedule.enabled } });
    await app.refresh();
  });
}
</script>
<template>
  <div class="library-toolbar">
    <p class="helper">按本机时区运行。关闭窗口后在托盘继续；明确退出后停止调度。</p>
    <el-button type="primary" @click="edit()"><Icon name="plus" :size="16" />新建计划</el-button>
  </div>
  <section class="panel">
    <el-table :data="app.schedules" empty-text="还没有定时计划"
      ><el-table-column label="启用" width="80"
        ><template #default="{ row }"
          ><el-switch
            :model-value="row.enabled"
            @change="toggle(row)" /></template></el-table-column
      ><el-table-column prop="name" label="计划名称" /><el-table-column label="执行任务"
        ><template #default="{ row }">{{
          app.tasks.find((t) => t.id === row.taskId)?.name || '任务已删除'
        }}</template></el-table-column
      ><el-table-column prop="deviceSerial" label="设备" /><el-table-column label="频率"
        ><template #default="{ row }">{{
          row.kind === 'interval'
            ? `每 ${row.intervalMinutes} 分钟`
            : row.kind === 'daily'
              ? `每天 ${row.time}`
              : `每周 ${row.weekdays.join('、')} · ${row.time}`
        }}</template></el-table-column
      ><el-table-column label="下次运行"
        ><template #default="{ row }">{{ dateText(row.nextRunAt) }}</template></el-table-column
      ><el-table-column label="操作" width="130"
        ><template #default="{ row }"
          ><el-button link type="primary" @click="edit(row)">编辑</el-button
          ><el-button link type="danger" @click="remove(row.id)">删除</el-button></template
        ></el-table-column
      ></el-table
    >
  </section>
  <div class="hint-panel">
    <Icon name="calendar" />
    <div>
      <b>可预测的运行节奏</b>
      <p>错过的计划不补跑。同一计划正在排队或运行时，跳过重复触发。</p>
    </div>
  </div>
  <el-dialog v-model="visible" title="定时计划" width="510"
    ><el-form v-if="draft" label-position="top"
      ><el-form-item label="计划名称"><el-input v-model="draft.name" /></el-form-item
      ><el-form-item label="任务"
        ><el-select v-model="draft.taskId" style="width: 100%"
          ><el-option
            v-for="task in app.tasks"
            :key="task.id"
            :value="task.id"
            :label="task.name" /></el-select></el-form-item
      ><el-form-item label="设备 serial"
        ><el-select
          v-model="draft.deviceSerial"
          filterable
          allow-create
          default-first-option
          style="width: 100%"
          placeholder="选择设备或输入已知 serial"
          ><el-option
            v-for="device in app.devices"
            :key="device.serial"
            :value="device.serial"
            :label="app.deviceName(device.serial)" /></el-select></el-form-item
      ><el-form-item label="运行频率"
        ><el-radio-group v-model="draft.kind"
          ><el-radio-button value="daily">每天</el-radio-button
          ><el-radio-button value="weekly">每周</el-radio-button
          ><el-radio-button value="interval">固定间隔</el-radio-button></el-radio-group
        ></el-form-item
      ><el-form-item v-if="draft.kind !== 'interval'" label="运行时间"
        ><el-time-picker
          v-model="draft.time"
          format="HH:mm"
          value-format="HH:mm"
          :clearable="false" /></el-form-item
      ><el-form-item v-if="draft.kind === 'weekly'" label="星期"
        ><el-checkbox-group v-model="draft.weekdays"
          ><el-checkbox-button
            v-for="(day, index) in ['一', '二', '三', '四', '五', '六', '日']"
            :key="day"
            :value="index + 1"
            >{{ day }}</el-checkbox-button
          ></el-checkbox-group
        ></el-form-item
      ><el-form-item v-if="draft.kind === 'interval'" label="间隔（分钟）"
        ><el-input-number v-model="draft.intervalMinutes" :min="1" :max="525600" /></el-form-item
      ><el-switch v-model="draft.enabled" active-text="启用此计划" /></el-form
    ><template #footer
      ><el-button @click="visible = false">取消</el-button
      ><el-button
        type="primary"
        :loading="busy"
        :disabled="!draft?.taskId || !draft?.deviceSerial"
        @click="saveSchedule"
        >保存计划</el-button
      ></template
    ></el-dialog
  >
</template>
