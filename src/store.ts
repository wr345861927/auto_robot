import { computed, ref } from 'vue';
import { defineStore } from 'pinia';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { ElMessage } from 'element-plus';
import type {
  Bootstrap,
  DeviceInfo,
  RunRecord,
  LogEntry,
  TaskDefinition,
  AssetDefinition,
  ScheduleDefinition,
  DeviceProfile,
  Settings,
} from './types';
export const native = isTauri();
export async function ipc<T = void>(
  command: string,
  args: Record<string, unknown> = {},
): Promise<T> {
  if (!native) throw new Error('此操作需要在桌面应用中运行。浏览器预览可编辑任务草稿。');
  return invoke<T>(command, args);
}
export async function attempt<T>(fn: () => Promise<T>, success?: string): Promise<T | undefined> {
  try {
    const result = await fn();
    if (success) ElMessage.success(success);
    return result;
  } catch (error) {
    if (error !== 'cancel' && error !== 'close') ElMessage.error(String(error));
    return undefined;
  }
}
export const useAppStore = defineStore('app', () => {
  const drafts = ref<Record<string, TaskDefinition>>({}),
    draftHistory = ref<Record<string, string[]>>({});
  const page = ref('devices'),
    tasks = ref<TaskDefinition[]>([]),
    assets = ref<AssetDefinition[]>([]),
    profiles = ref<DeviceProfile[]>([]),
    schedules = ref<ScheduleDefinition[]>([]),
    runs = ref<RunRecord[]>([]),
    devices = ref<DeviceInfo[]>([]),
    logs = ref<LogEntry[]>([]),
    selectedSerial = ref(''),
    editorTask = ref<TaskDefinition | null>(null),
    editorNodeId = ref(''),
    editorShowConfig = ref(false),
    loading = ref(false),
    dataDir = ref(''),
    visionReady = ref(false),
    visionError = ref(''),
    connectionError = ref('');
  const settings = ref<Settings>({
    adbPath: '',
    previewIntervalMs: 1000,
    retentionDays: 7,
    visionWorkers: 2,
    screenSource: 'screenshot',
    streamFps: 10,
  });
  const connected = computed(() => devices.value.filter((d) => d.state === 'device'));
  const running = computed(() =>
    runs.value.filter((r) => ['running', 'pausing', 'paused', 'queued'].includes(r.status)),
  );
  let timer: ReturnType<typeof setInterval> | undefined;
  const listeners: UnlistenFn[] = [];
  let polling = false;
  async function refresh() {
    if (!native) return;
    const data = await ipc<Bootstrap>('bootstrap');
    tasks.value = data.tasks;
    assets.value = data.assets;
    profiles.value = data.profiles;
    schedules.value = data.schedules;
    runs.value = data.runs;
    settings.value = data.settings;
    dataDir.value = data.dataDir;
    visionReady.value = data.visionReady;
    visionError.value = data.visionError || '';
  }
  async function refreshDevices() {
    if (!native || polling) return;
    polling = true;
    try {
      devices.value = await ipc<DeviceInfo[]>('list_devices');
      for (const device of connected.value) {
        if (profiles.value.some((p) => p.serial === device.serial)) continue;
        const profile: DeviceProfile = {
          schemaVersion: 1,
          serial: device.serial,
          name: device.model || device.serial,
        };
        await ipc('save_profile', { profile });
        if (!profiles.value.some((p) => p.serial === device.serial)) profiles.value.push(profile);
      }
      connectionError.value = '';
      if (!selectedSerial.value) selectedSerial.value = connected.value[0]?.serial || '';
    } catch (e) {
      connectionError.value = String(e);
    } finally {
      polling = false;
    }
  }
  async function init() {
    loading.value = true;
    try {
      if (native) {
        await refresh();
        await refreshDevices();
        listeners.push(
          await listen<RunRecord>('run-updated', (e) => {
            const index = runs.value.findIndex((r) => r.id === e.payload.id);
            if (index < 0) runs.value.unshift(e.payload);
            else runs.value[index] = e.payload;
          }),
        );
        listeners.push(
          await listen<LogEntry>('run-log', (e) => {
            logs.value.push(e.payload);
            if (logs.value.length > 1500) logs.value.splice(0, 500);
          }),
        );
        timer = setInterval(refreshDevices, 5000);
      }
    } catch (e) {
      connectionError.value = String(e);
    } finally {
      loading.value = false;
    }
  }
  function dispose() {
    if (timer) clearInterval(timer);
    listeners.forEach((fn) => fn());
  }
  async function saveTask(task: TaskDefinition) {
    const saved = native ? await ipc<TaskDefinition>('save_task', { task }) : task;
    const index = tasks.value.findIndex((t) => t.id === saved.id);
    if (index < 0) tasks.value.push(saved);
    else tasks.value[index] = saved;
    return saved;
  }
  function editTask(task: TaskDefinition, nodeId = '', showConfig = false) {
    editorNodeId.value = nodeId;
    editorShowConfig.value = showConfig;
    editorTask.value = task;
    page.value = 'editor';
  }
  function deviceName(serial: string) {
    return (
      profiles.value.find((p) => p.serial === serial)?.name ||
      devices.value.find((d) => d.serial === serial)?.model ||
      serial
    );
  }
  async function stopAll() {
    await attempt(() => ipc('stop_all'), '已请求停止全部任务');
  }
  return {
    drafts,
    draftHistory,
    page,
    tasks,
    assets,
    profiles,
    schedules,
    runs,
    devices,
    logs,
    selectedSerial,
    editorTask,
    editorNodeId,
    editorShowConfig,
    loading,
    dataDir,
    visionReady,
    visionError,
    connectionError,
    settings,
    connected,
    running,
    refresh,
    refreshDevices,
    init,
    dispose,
    saveTask,
    editTask,
    deviceName,
    stopAll,
  };
});
