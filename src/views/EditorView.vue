<script setup lang="ts">
import { computed, nextTick, onMounted, onUnmounted, ref, watch } from 'vue';
import { VueFlow, Handle, Position, useVueFlow } from '@vue-flow/core';
import type { Connection } from '@vue-flow/core';
import { Background } from '@vue-flow/background';
import { Controls } from '@vue-flow/controls';
import { MiniMap } from '@vue-flow/minimap';
import { ElMessage, ElMessageBox } from 'element-plus';
import { useAppStore, ipc, attempt, native } from '../store';
import {
  clone,
  uid,
  newTask,
  nodeMeta,
  handlesFor,
  handleLabel,
  statusNames,
  effectiveCapturePolicy,
} from '../types';
import type {
  TaskDefinition,
  NodeDefinition,
  NodeType,
  Frame,
  Rect,
  UiNode,
  CapturePolicy,
} from '../types';
import Icon from '../components/Icon.vue';
import NodeProperties from '../components/NodeProperties.vue';
import ScreenInspector from '../components/ScreenInspector.vue';
import RunLauncher from '../components/RunLauncher.vue';
import VariablesEditor from '../components/VariablesEditor.vue';
import { parallelErrors, regionNodes } from '../parallel';
import { nextSmartName, smartError } from '../smartOcr';
interface EditorEdge {
  id: string;
  source: string;
  target: string;
  sourceHandle?: string;
  label?: string;
  type?: string;
  animated?: boolean;
  style?: { stroke: string };
}
interface EditorNode {
  id: string;
  type: string;
  position: { x: number; y: number };
  data: NodeDefinition;
}
const app = useAppStore();
const draft = ref<TaskDefinition>(clone(app.editorTask || newTask(app.settings))),
  nodes = ref<EditorNode[]>([]),
  edges = ref<EditorEdge[]>([]),
  selectedId = ref(''),
  selectedEdge = ref(''),
  history = ref<string[]>([]),
  saving = ref(false),
  errors = ref<string[]>([]),
  inspector = ref(false),
  taskConfig = ref(false),
  logOpen = ref(true),
  variableJson = ref('{}'),
  dirty = ref(false),
  lastSaved = ref(''),
  loadBaseline = ref(''),
  search = ref(''),
  logBranch = ref(''),
  stepBranch = ref('');
const clearedLogIds = ref(new Set<string>());
const capturePolicy = computed(() => effectiveCapturePolicy(draft.value, app.settings));
function updateCapturePolicy(change: Partial<CapturePolicy>) {
  checkpoint();
  draft.value.capturePolicy = {
    screenSource: capturePolicy.value.screenSource,
    streamFps: capturePolicy.value.streamFps,
    ...change,
  };
}
const { screenToFlowCoordinate, fitView, updateNodeInternals } = useVueFlow('task-editor');
const activeRun = computed(() =>
  app.runs.find(
    (r) =>
      (r.taskId === draft.value.id || r.activities?.some((a) => a.taskId === draft.value.id)) &&
      ['running', 'pausing', 'paused', 'queued'].includes(r.status),
  ),
);
const editorLogs = computed(() =>
  app.logs
    .filter(
      (l) =>
        !clearedLogIds.value.has(l.id) &&
        (l.data?.taskId === draft.value.id ||
          app.runs.find((r) => r.id === l.runId)?.taskId === draft.value.id) &&
        (!logBranch.value || l.data?.branchId === logBranch.value),
    )
    .slice(-100),
);
function clearDebugLogs() {
  const ids = new Set(clearedLogIds.value);
  for (const log of app.logs) {
    if (
      log.data?.taskId === draft.value.id ||
      app.runs.find((run) => run.id === log.runId)?.taskId === draft.value.id
    ) {
      ids.add(log.id);
    }
  }
  const cachedIds = new Set(app.logs.map((log) => log.id));
  clearedLogIds.value = new Set([...ids].filter((id) => cachedIds.has(id)));
  errors.value = [];
  logBranch.value = '';
}
// 有存档的任务按存档比对；未存档任务用进入编辑器时的状态，避免空任务也能点“取消”。
const discardable = computed(() =>
  app.tasks.some((t) => t.id === draft.value.id)
    ? dirty.value
    : taskSnapshot(serialize()) !== loadBaseline.value,
);
const selectedNode = computed({
  get: () => nodes.value.find((n) => n.id === selectedId.value)?.data as NodeDefinition | undefined,
  set: (v: NodeDefinition | undefined) => {
    const n = nodes.value.find((n) => n.id === selectedId.value);
    if (n && v) n.data = v;
  },
});
const variableEditor = ref<InstanceType<typeof VariablesEditor>>(),
  calibrating = ref(false);
const groups = ['感知', '动作', '逻辑'];
function edgeStyle(handle: string) {
    if (handle === 'error') {
        return { stroke: 'var(--app-danger)' };
    }
    if (handle === 'false') {
        return { stroke: 'var(--app-branch)' };
    }
}
function applyTask(task: TaskDefinition) {
  draft.value = clone(task);
  nodes.value = task.nodes.map((n) => ({
    id: n.id,
    type: 'automation',
    position: clone(n.position),
    data: clone(n),
  }));
  edges.value = task.edges.map((e) => ({
    ...e,
    label: handleLabel[e.sourceHandle] || e.sourceHandle,
    type: 'smoothstep',
    animated: false,
    style: edgeStyle(e.sourceHandle),
  }));
  selectedEdge.value = '';
  if (!nodes.value.some((n) => n.id === selectedId.value)) selectedId.value = '';
}
function load(task: TaskDefinition) {
  applyTask(task);
  selectedId.value = app.editorNodeId;
  taskConfig.value = app.editorShowConfig;
  app.editorNodeId = '';
  app.editorShowConfig = false;
  // 撤销栈按任务保存在 store 中，切换菜单或进入子流程后返回时仍可继续撤销。
  history.value = [...(app.draftHistory[task.id] || [])];
  errors.value = [];
  lastSaved.value = app.tasks.some((t) => t.id === task.id)
    ? taskSnapshot(app.tasks.find((t) => t.id === task.id)!)
    : '';
  // 未存档任务没有存档可比对，用进入编辑器时的状态判断“取消”是否有意义。
  loadBaseline.value = taskSnapshot(serialize());
  dirty.value = taskSnapshot(serialize()) !== lastSaved.value;
}
function taskSnapshot(task: TaskDefinition): string {
  // 对象字段顺序不代表流程修改；递归排序字段，同时保留数组顺序和实际值。
  return JSON.stringify(task, (_key, value) => {
    if (value && typeof value === 'object' && !Array.isArray(value)) {
      return Object.fromEntries(
        Object.keys(value)
          .sort()
          .map((key) => [key, value[key]]),
      );
    }
    return value;
  });
}
function serialize(): TaskDefinition {
  return {
    ...clone(draft.value),
    nodes: nodes.value.map(
      (n) => ({ ...clone(n.data), id: n.id, position: clone(n.position) }) as NodeDefinition,
    ),
    edges: edges.value.map((e) => ({
      id: e.id,
      source: e.source,
      target: e.target,
      sourceHandle: e.sourceHandle || 'success',
    })),
  };
}
function checkpoint() {
  const snapshot = JSON.stringify(serialize());
  // 重复状态（例如反复聚焦属性面板）不占用撤销栈，避免撤销看起来没有反应。
  if (snapshot !== history.value[history.value.length - 1]) history.value.push(snapshot);
  if (history.value.length > 60) history.value.shift();
  app.draftHistory[draft.value.id] = [...history.value];
}
function undo() {
  const previous = history.value.pop();
  if (!previous) return;
  const taskId = draft.value.id;
  const remaining = [...history.value];
  applyTask(JSON.parse(previous) as TaskDefinition);
  history.value = remaining;
  app.draftHistory[taskId] = [...remaining];
  errors.value = [];
  dirty.value = taskSnapshot(serialize()) !== lastSaved.value;
}
async function discard() {
  const taskId = draft.value.id;
  const archived = app.tasks.find((t) => t.id === taskId);
  const restored = clone(archived || app.editorTask || draft.value);
  try {
    await ElMessageBox.confirm(
      archived
        ? '放弃未保存的更改，恢复为存档中的状态？'
        : '放弃当前的编辑内容，恢复为本次编辑开始时的状态？',
      '取消修改',
      { type: 'warning', confirmButtonText: '取消修改', cancelButtonText: '继续编辑' },
    );
  } catch {
    return;
  }
  // 放弃修改同时清空该任务的撤销栈，避免撤销回到已放弃的状态。
  app.draftHistory[taskId] = [];
  load(restored);
  app.drafts[taskId] = serialize();
  ElMessage.success(archived ? '已恢复为存档中的状态' : '已恢复为编辑开始时的状态');
}
watch(
  () => app.editorTask,
  (task) => {
    if (task && task.id !== draft.value.id) load(app.drafts[task.id] || task);
  },
);
watch(
  [nodes, edges, draft],
  () => {
    dirty.value = taskSnapshot(serialize()) !== lastSaved.value;
    for (const edge of edges.value) {
      const source = nodes.value.find((n) => n.id === edge.source)?.data;
      if (source) edge.label = outletLabel(source, edge.sourceHandle || 'success');
    }
  },
  { deep: true },
);
watch(
  () =>
    nodes.value.map((n) => `${n.id}:${handlesFor(n.data.type, n.data.params).join(',')}`).join(';'),
  async () => {
    await nextTick();
    updateNodeInternals(nodes.value.map((n) => n.id));
  },
);
watch(
  () => activeRun.value?.activities,
  async (activities) => {
    await nextTick();
    updateNodeInternals(nodes.value.map((n) => n.id));
    if (
      stepBranch.value &&
      !activities?.some((a) => a.id === stepBranch.value && a.status === 'paused')
    )
      stepBranch.value = '';
  },
);
function addNode(type: NodeType, position?: { x: number; y: number }) {
  if (type === 'join') return;
  checkpoint();
  const id = uid(),
    meta = nodeMeta[type];
  const definition: NodeDefinition = {
    id,
    type,
    label: meta.label,
    position: position || {
      x: 120 + (nodes.value.length % 3) * 260,
      y: 120 + Math.floor(nodes.value.length / 3) * 150,
    },
    params: { ...clone(meta.defaults), freshScreen: true },
    breakpoint: false,
  };
    if (type === 'smartOcr') {
        definition.params.output = nextSmartName(serialize());
    }
  nodes.value.push({ id, type: 'automation', position: definition.position, data: definition });
  if (type === 'parallel') {
    const joinId = uid();
    definition.params = {
      output: `parallelResult${nodes.value.filter((n) => n.data.type === 'parallel').length > 1 ? nodes.value.filter((n) => n.data.type === 'parallel').length : ''}`,
      joinId,
      branches: [
        { id: uid(), name: '分支A' },
        { id: uid(), name: '分支B' },
      ],
    };
    const join: NodeDefinition = {
      id: joinId,
      type: 'join',
      label: '并行汇合',
      position: { x: definition.position.x + 540, y: definition.position.y },
      params: { parallelId: id },
      breakpoint: false,
    };
    nodes.value.push({ id: joinId, type: 'automation', position: join.position, data: join });
    for (const branch of definition.params.branches)
      edges.value.push({
        id: uid(),
        source: id,
        target: joinId,
        sourceHandle: branch.id,
        label: branch.name,
        type: 'smoothstep',
      });
  }
  selectedId.value = id;
  if (nodes.value.length === (type === 'parallel' ? 2 : 1)) draft.value.entryNodeId = id;
}
function dragStart(event: DragEvent, type: NodeType) {
  event.dataTransfer?.setData('application/auto-robot-node', type);
  if (event.dataTransfer) event.dataTransfer.effectAllowed = 'copy';
}
function drop(event: DragEvent) {
  event.preventDefault();
  const type = event.dataTransfer?.getData('application/auto-robot-node') as NodeType;
  if (type && nodeMeta[type])
    addNode(type, screenToFlowCoordinate({ x: event.clientX, y: event.clientY }));
}
function connect(connection: Connection) {
  if (connection.source === connection.target) return;
  checkpoint();
  const sourceHandle = connection.sourceHandle || 'success';
  edges.value = edges.value.filter(
    (e) => !(e.source === connection.source && (e.sourceHandle || 'success') === sourceHandle),
  );
  edges.value.push({
    id: uid(),
    source: connection.source,
    target: connection.target,
    sourceHandle,
    label: handleLabel[sourceHandle],
    type: 'smoothstep',
    style: edgeStyle(sourceHandle),
  });
}
function outletLabel(data: NodeDefinition, handle: string) {
  return data.type === 'parallel'
    ? data.params.branches?.find((b: { id: string }) => b.id === handle)?.name || handle
    : handleLabel[handle];
}
function nodeStates(id: string) {
  return (
    activeRun.value?.activities?.filter((a) => a.taskId === draft.value.id && a.nodeId === id) || []
  );
}
function nodeExecuting(id: string) {
  return nodeStates(id).some((a) => ['running', 'waitingDevice'].includes(a.status));
}
const logBranches = computed(() => [
  ...new Map(
    app.logs
      .filter(
        (log) =>
          log.data?.branchId &&
          (log.data?.taskId === draft.value.id ||
            app.runs.find((r) => r.id === log.runId)?.taskId === draft.value.id),
      )
      .map((log) => [
        log.data.branchId,
        { id: log.data.branchId, name: log.data.branchName || '主流程' },
      ]),
  ).values(),
]);
function joinProgress(id: string) {
  const start = nodes.value.find((n) => n.data.params.joinId === id);
  const ids = start?.data.params.branches?.map((b: { id: string }) => b.id) || [];
  const activities = activeRun.value?.activities?.filter((a) => ids.includes(a.id)) || [];
  return activities.length
    ? `已完成 ${activities.filter((a) => a.status === 'completed').length} / ${ids.length}`
    : '';
}
function addBranch() {
  const node = selectedNode.value;
  if (!node || node.type !== 'parallel' || node.params.branches.length >= 4) return;
  checkpoint();
  const name = ['分支A', '分支B', '分支C', '分支D'].find(
    (name) => !node.params.branches.some((b: { name: string }) => b.name === name),
  )!;
  const branch = { id: uid(), name };
  node.params.branches.push(branch);
  edges.value.push({
    id: uid(),
    source: node.id,
    target: node.params.joinId,
    sourceHandle: branch.id,
    label: name,
    type: 'smoothstep',
  });
}
function removeBranch(id: string) {
  const node = selectedNode.value;
  if (!node || node.params.branches.length <= 2) return;
  checkpoint();
  const graph = serialize();
  graph.edges = graph.edges.filter((e) => e.source !== node.id || e.sourceHandle === id);
  const removed = regionNodes(graph, node);
  node.params.branches = node.params.branches.filter((b: { id: string }) => b.id !== id);
  nodes.value = nodes.value.filter((n) => !removed.has(n.id));
  edges.value = edges.value.filter(
    (e) =>
      !removed.has(e.source) &&
      !removed.has(e.target) &&
      !(e.source === node.id && e.sourceHandle === id),
  );
}
function removeNode() {
  if (!selectedId.value) return;
  checkpoint();
  const selected = selectedNode.value;
  const start =
    selected?.type === 'join'
      ? nodes.value.find((n) => n.id === selected.params.parallelId)?.data
      : selected;
  const removed =
    start?.type === 'parallel'
      ? new Set([start.id, start.params.joinId, ...regionNodes(serialize(), start)])
      : new Set([selectedId.value]);
  nodes.value = nodes.value.filter((n) => !removed.has(n.id));
  edges.value = edges.value.filter((e) => !removed.has(e.source) && !removed.has(e.target));
  if (!nodes.value.some((n) => n.id === draft.value.entryNodeId))
    draft.value.entryNodeId = nodes.value[0]?.id || '';
  selectedId.value = '';
}
function copyNode() {
  const node = nodes.value.find((n) => n.id === selectedId.value);
  if (!node) return;
  if (node.data.type === 'parallel' || node.data.type === 'join') {
    const start =
      node.data.type === 'parallel'
        ? node.data
        : nodes.value.find((n) => n.id === node.data.params.parallelId)?.data;
    if (!start) return;
    checkpoint();
    const ids = new Set([start.id, start.params.joinId, ...regionNodes(serialize(), start)]);
    const mapping = new Map([...ids].map((id) => [id, uid()]));
    const branches = new Map<string, string>(
      start.params.branches.map((b: { id: string }) => [b.id, uid()]),
    );
    const copies = nodes.value
      .filter((n) => ids.has(n.id))
      .map((n) => {
        const copy = clone(n);
        copy.id = mapping.get(n.id)!;
        copy.data.id = copy.id;
        copy.position = { x: n.position.x + 40, y: n.position.y + 260 };
        copy.data.position = clone(copy.position);
        if (copy.data.type === 'parallel') {
          copy.data.params.joinId = mapping.get(start.params.joinId);
          copy.data.params.branches.forEach((b: { id: string }) => (b.id = branches.get(b.id)!));
        }
        if (copy.data.type === 'join') copy.data.params.parallelId = mapping.get(start.id);
        return copy;
      });
    const lines = edges.value
      .filter((e) => ids.has(e.source) && ids.has(e.target))
      .map((e) => ({
        ...clone(e),
        id: uid(),
        source: mapping.get(e.source)!,
        target: mapping.get(e.target)!,
        sourceHandle: branches.get(e.sourceHandle || '') || e.sourceHandle,
      }));
    nodes.value.push(...copies);
    edges.value.push(...lines);
    selectedId.value = mapping.get(start.id)!;
    return;
  }
  checkpoint();
  const id = uid();
  nodes.value.push({
    ...clone(node),
    id,
    position: { x: node.position.x + 40, y: node.position.y + 70 },
    data: { ...clone(node.data), id, label: node.data.label + ' 副本' },
  });
  selectedId.value = id;
}
function localValidate(task: TaskDefinition) {
  const errors: string[] = [];
  if (!task.name.trim()) errors.push('请填写任务名称。');
  if (!task.nodes.some((n) => n.id === task.entryNodeId)) errors.push('缺少有效起点节点。');
  const adjacency = new Map<string, string[]>();
  task.edges.forEach((e) => {
    adjacency.set(e.source, [...(adjacency.get(e.source) || []), e.target]);
    if (!task.nodes.find((n) => n.id === e.target)) errors.push('连线目标不存在。');
  });
  const done = new Set<string>(),
    visiting = new Set<string>();
  function visit(id: string): boolean {
    if (visiting.has(id)) return true;
    if (done.has(id)) return false;
    visiting.add(id);
    for (const next of adjacency.get(id) || []) if (visit(next)) return true;
    visiting.delete(id);
    done.add(id);
    return false;
  }
  if (task.nodes.some((n) => visit(n.id)))
    errors.push('流程不能直接形成环。请使用循环节点执行子流程。');
  task.nodes.forEach((n) => {
    if (n.type === 'smartOcr') {
        const problem = smartError(n.params);
        if (problem) {
            errors.push(n.label + '：' + problem);
        }
    }
    if (n.type === 'loop' && !(n.params.count > 0 || n.params.durationSecs > 0))
      errors.push(`${n.label}：请配置最大次数或秒数。`);
    if (['loop', 'subflow'].includes(n.type) && !n.params.taskId)
      errors.push(`${n.label}：请选择子流程。`);
    if (n.type === 'match' && !n.params.assetIds?.length)
      errors.push(`${n.label}：请选择至少一张图片。`);
  });
  errors.push(...parallelErrors(task, app.tasks));
  return errors;
}
async function validate() {
  const task = serialize();
  errors.value = native
    ? (await attempt(() => ipc<string[]>('validate_task', { task }))) || ['校验未完成']
    : localValidate(task);
  if (!errors.value.length) ElMessage.success('流程校验通过');
  return !errors.value.length;
}
async function save() {
  saving.value = true;
  try {
    const task = serialize();
    task.updatedAt = new Date().toISOString();
    errors.value = native ? await ipc<string[]>('validate_task', { task }) : localValidate(task);
    if (errors.value.length) {
      ElMessage.warning('请先处理流程校验问题');
      return;
    }
    const saved = await app.saveTask(task);
    app.editorTask = saved;
    draft.value.updatedAt = saved.updatedAt;
    lastSaved.value = taskSnapshot(serialize());
    dirty.value = false;
    ElMessage.success(native ? '任务已保存' : '草稿已保存在本次浏览器会话中');
  } catch (e) {
    ElMessage.error(String(e));
  } finally {
    saving.value = false;
  }
}
async function control(action: string) {
  if (activeRun.value)
    await attempt(() =>
      ipc('control_run', {
        runId: activeRun.value!.id,
        action: action === 'step' && stepBranch.value ? `step:${stepBranch.value}` : action,
      }),
    );
}
function keydown(e: KeyboardEvent) {
    if ((e.target as HTMLElement).closest('.smart-ocr-dialog')) {
        return;
    }
  if ((e.target as HTMLElement).closest('input,textarea,[contenteditable=true]')) return;
  if ((e.ctrlKey || e.metaKey) && e.key === 's') {
    e.preventDefault();
    save();
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 'z') {
    e.preventDefault();
    undo();
  }
  if ((e.ctrlKey || e.metaKey) && e.key === 'd') {
    e.preventDefault();
    copyNode();
  }
  if (e.key === 'Delete') {
    if (selectedEdge.value) {
      checkpoint();
      edges.value = edges.value.filter((edge) => edge.id !== selectedEdge.value);
      selectedEdge.value = '';
    } else removeNode();
  }
}
function applySelection(selection: {
  frame: Frame;
  rect?: Rect;
  point?: { x: number; y: number };
  swipe?: { x1: number; y1: number; x2: number; y2: number };
  ui?: UiNode;
}) {
  const node = selectedNode.value;
  if (!node) return;
  checkpoint();
  const previous = draft.value.calibration;
  draft.value.calibration = {
    width: selection.frame.width,
    height: selection.frame.height,
    ...(previous?.width === selection.frame.width && previous?.height === selection.frame.height
      ? { viewport: previous.viewport }
      : {}),
  };
  if (['ocr', 'match'].includes(node.type) && selection.rect) node.params.roi = selection.rect;
  if (['click', 'longPress'].includes(node.type) && selection.point) {
    node.params.x = selection.point.x;
    node.params.y = selection.point.y;
    delete node.params.target;
  }
  if (node.type === 'swipe' && selection.swipe) Object.assign(node.params, selection.swipe);
  if (node.type === 'locate' && selection.ui) {
    const ui = selection.ui;
    node.params.field = ui.resourceId ? 'resourceId' : ui.text ? 'text' : 'contentDesc';
    node.params.value = ui.resourceId || ui.text || ui.contentDesc;
  }
}
function openConfig() {
  variableJson.value = JSON.stringify(draft.value.variables, null, 2);
  taskConfig.value = true;
}
async function calibrateTask() {
  if (!native || !app.selectedSerial || calibrating.value) return;
  const serial = app.selectedSerial,
    taskId = draft.value.id;
  calibrating.value = true;
  try {
    const frame = await ipc<Frame>('capture_screen', { serial });
    if (draft.value.id !== taskId || app.selectedSerial !== serial || frame.serial !== serial) {
      ElMessage.warning('任务或设备已切换，请重新校准');
      return;
    }
    if (!(frame.width > 0 && frame.height > 0)) throw new Error('截图尺寸无效，请重新获取设备截图');
    const viewport =
      draft.value.viewportMode === 'blackBars'
        ? (
            await ipc<{ bounds: Rect }>('inspect_frame', {
              frameId: frame.id,
              kind: 'viewport',
              params: {},
            })
          ).bounds
        : undefined;
    if (draft.value.id !== taskId || app.selectedSerial !== serial)
      throw new Error('任务或设备已切换，请重新校准');
    checkpoint();
    draft.value.calibration = {
      width: frame.width,
      height: frame.height,
      ...(viewport ? { viewport } : {}),
    };
    ElMessage.success(`已记录当前任务分辨率 ${frame.width} × ${frame.height}，保存后生效`);
  } catch (error) {
    ElMessage.error(String(error));
  } finally {
    calibrating.value = false;
  }
}
function applyConfig() {
  if (variableEditor.value?.validate()) taskConfig.value = false;
}
function openSubflow(id: string) {
  const task = app.tasks.find((t) => t.id === id);
  if (task) {
    app.drafts[draft.value.id] = serialize();
    app.editTask(task);
  }
}
onMounted(() => {
  load(app.drafts[draft.value.id] || app.editorTask || draft.value);
  window.addEventListener('keydown', keydown);
});
onUnmounted(() => {
  app.drafts[draft.value.id] = serialize();
  window.removeEventListener('keydown', keydown);
});
</script>
<template>
  <div class="editor-shell">
    <div class="editor-toolbar">
      <div class="editor-title">
        <button class="icon-button" aria-label="返回任务库" @click="app.page = 'tasks'">
          <Icon name="arrow" :size="18" style="transform: rotate(180deg)" />
        </button>
        <div>
            <el-input v-model="draft.name" aria-label="任务名称" class="task-name-input" />
            <span class="editor-save-status">
                <span class="status-dot" :class="dirty ? 'warning' : 'good'" />
                {{ !native ? '会话草稿' : dirty ? '未保存的更改' : '已保存' }} · {{ nodes.length }} 个节点
            </span>
        </div>
      </div>
      <div class="actions">
        <el-tooltip content="撤销 Ctrl+Z"
          ><el-button aria-label="撤销上一步" :disabled="!history.length" @click="undo"
            ><Icon name="undo" :size="17" /></el-button></el-tooltip
        ><el-button @click="openConfig"><Icon name="settings" :size="16" />任务设置</el-button
        ><el-button @click="validate">校验</el-button
        ><el-tooltip content="放弃未保存的更改，恢复为存档中的状态"
          ><el-button :disabled="!discardable" @click="discard"
            ><Icon name="close" :size="16" />取消</el-button
          ></el-tooltip
        ><el-button :loading="saving" @click="save"><Icon name="save" :size="16" />保存</el-button
        ><RunLauncher
          v-if="!dirty && app.tasks.some((t) => t.id === draft.id)"
          :task="serialize()"
        /><el-button v-else type="primary" disabled
          ><Icon name="play" :size="14" />保存后运行</el-button
        >
      </div>
    </div>
    <div class="editor-main">
      <aside class="node-library">
        <div class="panel-title">
          <h3>节点库</h3>
          <span class="tiny-label">拖拽添加</span>
        </div>
        <div class="node-search">
          <el-input v-model="search" aria-label="搜索节点" placeholder="搜索节点" clearable
            ><template #prefix><Icon name="search" :size="14" /></template
          ></el-input>
        </div>
        <section v-for="group in groups" :key="group" class="node-group">
          <div class="node-group-title">{{ group }}</div>
          <button
            v-for="(meta, type) in Object.fromEntries(
              Object.entries(nodeMeta).filter(
                ([type, m]) => type !== 'join' && m.group === group && m.label.includes(search),
              ),
            )"
            :key="type"
            draggable="true"
            class="node-palette-item"
            @dragstart="dragStart($event, type as NodeType)"
            @click="addNode(type as NodeType)"
          >
            <span :style="{ '--node-color': meta.color }"
              ><Icon :name="meta.icon" :size="16" /></span
            >{{ meta.label }}<small aria-hidden="true">+</small>
          </button>
        </section>
        <div class="palette-help">
          拖动出口圆点连接节点<br />每个出口仅连接一个目标<br />Delete 删除 · Ctrl+D 复制
        </div>
      </aside>
      <div class="editor-canvas" @drop="drop" @dragover.prevent>
        <VueFlow
          id="task-editor"
          v-model:nodes="nodes"
          v-model:edges="edges"
          :min-zoom="0.2"
          :max-zoom="2"
          :default-viewport="{ x: 20, y: 20, zoom: 1 }"
          :delete-key-code="null"
          @connect="connect"
          @nodes-initialized="
            selectedId && fitView({ nodes: [selectedId], maxZoom: 1, padding: 0.5 })
          "
          @node-click="
            (event) => {
              selectedId = event.node.id;
              selectedEdge = '';
            }
          "
          @edge-click="
            (event) => {
              selectedEdge = event.edge.id;
              selectedId = '';
            }
          "
          @pane-click="
            () => {
              selectedId = '';
              selectedEdge = '';
            }
          "
          @node-drag-start="checkpoint"
          ><Background :gap="22" color="var(--app-grid-dot)" /><Controls /><MiniMap
            :width="128"
            :height="84"
            aria-label="流程缩略图"
            mask-color="rgb(228 237 230 / 65%)"
            pannable
            zoomable
            :node-color="
              (node) =>
                (node.data as NodeDefinition)?.type
                  ? nodeMeta[(node.data as NodeDefinition).type].color
                  : 'var(--app-muted)'
            " /><template #node-automation="{ id, data, selected }"
            ><div
              :class="[
                'automation-node',
                {
                  selected: selected || selectedId === id,
                  executing:
                    nodeExecuting(id) ||
                    (!activeRun?.activities && activeRun?.currentNodeId === id),
                },
              ]"
              :style="{ '--node-color': nodeMeta[data.type as NodeType].color }"
            >
              <Handle type="target" :position="Position.Left" />
              <div v-if="draft.entryNodeId === id" class="node-entry">起点</div>
              <div class="automation-node-title">
                <span class="node-symbol"
                  ><Icon :name="nodeMeta[data.type as NodeType].icon" :size="19" /></span
                ><strong :title="data.label">{{ data.label }}</strong
                ><span v-if="data.breakpoint" class="breakpoint-dot" title="断点" />
              </div>
              <div class="automation-node-type">
                {{ nodeMeta[data.type as NodeType].label }}
                <span v-if="data.params.output">→ {{ data.params.output }}</span>
              </div>
              <div v-for="state in nodeStates(id)" :key="state.id" class="node-activity">
                {{ state.name || '主流程' }} · {{ statusNames[state.status] }}
              </div>
              <div v-if="data.type === 'join'" class="helper">{{ joinProgress(id) }}</div>
              <div class="node-outlets">
                <span
                  v-for="handle in handlesFor(data.type, data.params)"
                  :key="handle"
                  :class="['outlet', handle]"
                  >{{ outletLabel(data, handle)
                  }}<Handle
                    :id="handle"
                    type="source"
                    :position="Position.Right"
                /></span>
              </div></div></template
        ></VueFlow>
        <div v-if="!nodes.length" class="canvas-empty">
          <Icon name="branch" :size="40" />
          <h3>搭建你的第一个流程</h3>
          <p>从左侧拖入节点，然后连接它们。</p>
        </div>
        <div v-if="selectedEdge" class="edge-floating">
          <span>已选择连线</span
          ><el-button
            size="small"
            type="danger"
            plain
            @click="
              checkpoint();
              edges = edges.filter((e) => e.id !== selectedEdge);
              selectedEdge = '';
            "
            >删除连线</el-button
          >
        </div>
      </div>
      <aside class="properties-panel" @focusin="checkpoint">
        <NodeProperties
          v-if="selectedNode"
          v-model="selectedNode"
          :task="serialize()"
          @checkpoint="checkpoint"
          @inspect="inspector = true"
          @remove="removeNode"
          @copy="copyNode"
          @entry="draft.entryNodeId = selectedId"
          @open-subflow="openSubflow"
          @add-branch="addBranch"
          @remove-branch="removeBranch"
        />
        <div v-else class="properties-empty">
          <Icon name="pointer" :size="31" />
          <h3>选择一个节点</h3>
          <p>点击画布中的节点，配置动作、条件和识别参数。</p>
          <div class="properties-tip">
            <Icon name="info" :size="16" />识别结果可作为后续节点的变量使用。
          </div>
        </div>
      </aside>
    </div>
    <div class="editor-log">
      <div class="editor-log-heading">
        <button type="button" :aria-expanded="logOpen" @click="logOpen = !logOpen">
          <Icon name="terminal" :size="16" />调试日志
          <span class="count-badge">{{ editorLogs.length }}</span>
        </button>
        <div class="actions">
          <el-select
            v-model="logBranch"
            size="small"
            clearable
            placeholder="全部分支日志"
            style="width: 150px"
          >
            <el-option
              v-for="branch in logBranches"
              :key="branch.id"
              :value="branch.id"
              :label="branch.name"
            />
          </el-select>
          <template v-if="activeRun"
            ><span class="run-status" :class="activeRun.status">{{
              statusNames[activeRun.status]
            }}</span
            ><el-button
              size="small"
              :disabled="activeRun.status === 'pausing'"
              @click="control(activeRun.status === 'paused' ? 'resume' : 'pause')"
              >{{ activeRun.status === 'paused' ? '继续' : '暂停' }}</el-button
            ><el-select
              v-if="activeRun.activities?.some((a) => a.id !== 'main' && a.status === 'paused')"
              v-model="stepBranch"
              size="small"
              placeholder="选择单步分支"
              style="width: 150px"
            >
              <el-option
                v-for="branch in activeRun.activities.filter((a) => a.status === 'paused')"
                :key="branch.id"
                :value="branch.id"
                :label="branch.name || '主流程'"
              /> </el-select
            ><el-button
              size="small"
              :disabled="
                activeRun.status !== 'paused' ||
                (!!activeRun.activities?.some((a) => a.id !== 'main' && a.status === 'paused') &&
                  !stepBranch)
              "
              @click="control('step')"
              ><Icon name="step" :size="13" />单步</el-button
            ><el-button size="small" type="danger" plain @click="control('stop')"
              >停止</el-button
            ></template
          ><el-button
            size="small"
            link
            title="清空当前任务的调试显示，保留运行历史"
            @click="clearDebugLogs"
            >清空日志</el-button
          ><el-button size="small" link @click="fitView({ padding: 0.25 })">适应画布</el-button>
        </div>
      </div>
      <div v-if="logOpen" class="log-entries">
          <div v-for="(error, i) in errors" :key="`error-${i}`" class="log-line error log-validation">
              <span class="log-level">校验</span>
              <span class="log-message">{{ error }}</span>
          </div>
          <div v-for="log in editorLogs" :key="log.id" :class="['log-line', log.level]">
              <time>{{ new Date(log.at).toLocaleTimeString() }}</time>
              <span class="log-level">{{ log.level.toUpperCase() }}</span>
              <span class="log-message">
                  <strong v-if="log.data?.branchName">[{{ log.data.branchName }}] </strong>
                  {{ log.message }}
              </span>
          </div>
        <div v-if="!editorLogs.length && !errors.length" class="log-placeholder">
          <span
            class="status-dot muted"
          />保存任务并选择设备开始调试。运行时，当前节点会在画布中高亮。
        </div>
      </div>
    </div>
    <el-dialog v-model="inspector" title="屏幕取点与区域校准" width="780" destroy-on-close
      ><div class="inspector-dialog-header">
        <el-select v-model="app.selectedSerial" placeholder="选择已连接设备"
          ><el-option
            v-for="device in app.connected"
            :key="device.serial"
            :value="device.serial"
            :label="app.deviceName(device.serial)" /></el-select
        ><span class="helper">选取内容将立即填入当前节点，并记录校准分辨率。</span>
      </div>
      <ScreenInspector
        :serial="app.selectedSerial"
        :inspect-kind="selectedNode?.type"
        :inspect-params="selectedNode?.params"
        :calibration="draft.calibration"
        :viewport-mode="draft.viewportMode"
        @selection="applySelection"
      /><template #footer
        ><el-button type="primary" @click="inspector = false">完成选择</el-button></template
      ></el-dialog
    >
    <el-dialog v-model="taskConfig" title="任务设置" width="560"
      ><el-form label-position="top"
        ><el-form-item label="任务说明"
          ><el-input v-model="draft.description" type="textarea" :rows="2" /></el-form-item
        ><el-form-item label="任务分类"
          ><el-radio-group v-model="draft.category"
            ><el-radio-button value="general">通用任务</el-radio-button
            ><el-radio-button value="game">游戏模板</el-radio-button
            ><el-radio-button value="subflow">子流程</el-radio-button></el-radio-group
          ></el-form-item
        >
        <div class="form-two">
          <el-form-item label="运行时长上限 / 秒"
            ><el-input-number
              v-model="draft.limits.maxDurationSecs"
              :min="1"
              :max="86400" /></el-form-item
          ><el-form-item label="最大执行步数"
            ><el-input-number v-model="draft.limits.maxSteps" :min="1" :max="1000000"
          /></el-form-item>
        </div>
        <el-form-item label="任务运行取屏方式">
          <el-radio-group
            :model-value="capturePolicy.screenSource"
            @update:model-value="
              updateCapturePolicy({ screenSource: $event as CapturePolicy['screenSource'] })
            "
          >
            <el-radio-button value="screenshot">截图缓存</el-radio-button>
            <el-radio-button value="video">视频流最新画面</el-radio-button>
          </el-radio-group>
          <p class="helper">
            根任务及其子流程、并行分支使用同一策略；节点选择“ADB
            重新截图”时仍强制重新截图。配置随任务包保存，不改变接收电脑的全局设置。
          </p>
          <p v-if="!draft.capturePolicy" class="helper">
            此旧任务尚未固定取屏方式，当前沿用本机默认；选择后保存可固定，导出时也会固定当前有效设置。
          </p>
          <el-button
            v-if="!draft.capturePolicy"
            link
            type="primary"
            @click="updateCapturePolicy({})"
          >
            固定当前取屏设置
          </el-button>
        </el-form-item>
        <el-form-item v-if="capturePolicy.screenSource === 'video'" label="任务视频帧率 / FPS">
          <el-input-number
            :model-value="capturePolicy.streamFps"
            :min="1"
            :max="60"
            :precision="0"
            @update:model-value="updateCapturePolicy({ streamFps: $event ?? 10 })"
          />
        </el-form-item>
        <el-form-item label="节点执行间隔 / 毫秒">
          <el-input-number
            :model-value="draft.nodeIntervalMs ?? 0"
            :min="0"
            :max="300000"
            :precision="0"
            :step="100"
            @update:model-value="draft.nodeIntervalMs = $event ?? 0"
          />
          <p class="helper">
            节点完成后等待指定时间再进入下一节点；0
            表示不等待。等待计入运行时长，不暂停视频流。子流程使用自身设置，并行分支分别等待。
          </p>
        </el-form-item>
        <el-form-item label="最多消耗道具次数"
          ><el-input-number v-model="draft.limits.maxConsumables" :min="0" :max="100000" />
          <p class="helper">默认 0，阻止标记为消耗道具的操作。</p></el-form-item
        ><el-form-item label="任务变量"
          ><VariablesEditor
            v-if="taskConfig"
            ref="variableEditor"
            v-model="draft.variables" /></el-form-item
        ><el-form-item label="显示区域">
          <el-select
            :model-value="draft.viewportMode || 'screen'"
            @update:model-value="
              (value: 'screen' | 'blackBars') => {
                checkpoint();
                draft.viewportMode = value;
                if (draft.calibration) delete draft.calibration.viewport;
              }
            "
          >
            <el-option value="screen" label="整个屏幕（默认）" />
            <el-option value="blackBars" label="自动排除屏幕边缘的纯黑条" />
          </el-select>
          <p class="helper">
            纯黑条模式需在制作设备重新记录屏幕；接收设备自动检测。它不识别状态栏、导航栏或普通深色界面。
          </p> </el-form-item
        ><el-form-item label="屏幕校准"
          ><div style="width: 100%">
            <div class="actions">
              <span v-if="draft.calibration"
                >{{ draft.calibration.width }} × {{ draft.calibration.height }}</span
              ><span v-else>当前任务未校准</span
              ><el-button
                v-if="draft.calibration"
                link
                :disabled="calibrating"
                @click="
                  checkpoint();
                  delete draft.calibration;
                "
                >清除</el-button
              >
            </div>
            <div class="inline-form">
              <el-select
                v-model="app.selectedSerial"
                placeholder="选择已连接设备"
                :disabled="calibrating"
                ><el-option
                  v-for="device in app.connected"
                  :key="device.serial"
                  :value="device.serial"
                  :label="app.deviceName(device.serial)" /></el-select
              ><el-button
                :loading="calibrating"
                :disabled="
                  !native || !app.connected.some((device) => device.serial === app.selectedSerial)
                "
                @click="calibrateTask"
                >使用当前设备截图校准</el-button
              >
            </div>
            <p class="helper">
              记录当前任务的屏幕分辨率，保存后生效。包含子流程的任务也需在这里校准；子流程的 OCR
              区域与坐标需分别取点。
            </p>
          </div></el-form-item
        ></el-form
      ><template #footer
        ><el-button type="primary" @click="applyConfig">确定</el-button></template
      ></el-dialog
    >
  </div>
</template>
