export type NodeType =
  | 'screenshot'
  | 'match'
  | 'ocr'
  | 'smartOcr'
  | 'locate'
  | 'click'
  | 'longPress'
  | 'swipe'
  | 'key'
  | 'text'
  | 'launch'
  | 'wait'
  | 'setVariable'
  | 'condition'
  | 'loop'
  | 'subflow'
  | 'end'
  | 'parallel'
  | 'join';
export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}
export interface Calibration {
  /** 制作设备截图宽度。 */
  width: number;
  /** 制作设备截图高度。 */
  height: number;
  /** 制作设备截图内的有效内容区域。 */
  viewport?: Rect;
}
export interface CapturePolicy {
  /** 节点复用画面时使用截图缓存或视频流。 */
  screenSource: 'screenshot' | 'video';
  /** 视频流采集帧率上限，取值为 1 至 60。 */
  streamFps: number;
}
export interface NodeDefinition {
  id: string;
  type: NodeType;
  label: string;
  position: { x: number; y: number };
  params: Record<string, any>;
  breakpoint: boolean;
}
export interface EdgeDefinition {
  id: string;
  source: string;
  target: string;
  sourceHandle: string;
}
export interface TaskDefinition {
  /** 任务结构版本。 */
  schemaVersion: 1;
  /** 任务唯一标识。 */
  id: string;
  /** 任务显示名称。 */
  name: string;
  /** 制作方填写的任务说明。 */
  description: string;
  /** 任务所属分类。 */
  category: 'game' | 'general' | 'subflow';
  /** 流程入口节点标识。 */
  entryNodeId: string;
  /** 流程节点列表。 */
  nodes: NodeDefinition[];
  /** 节点之间的执行连线。 */
  edges: EdgeDefinition[];
  /** 任务初始变量。 */
  variables: Record<string, any>;
  /** 节点完成后进入下一节点前的等待毫秒数，省略时为 0。 */
  nodeIntervalMs?: number;
  /** 运行时长、步骤和耗材限制。 */
  limits: { maxDurationSecs: number; maxSteps: number; maxConsumables: number };
  /** 制作设备的参考截图与内容区域。 */
  calibration?: Calibration;
  /** 使用整屏或排除边缘纯黑条。 */
  viewportMode?: 'screen' | 'blackBars';
  /** 根任务运行的取屏策略；旧任务缺失时沿用本机默认。 */
  capturePolicy?: CapturePolicy;
  /** 最近一次保存时间。 */
  updatedAt: string;
}
export interface AssetDefinition {
    /** 库内相对目录，用 / 分隔。旧素材与空字符串都归入根目录。 */
    folderPath?: string;
  /** 素材结构版本。 */
  schemaVersion?: 1;
  /** 素材唯一标识。 */
  id: string;
  /** 素材显示名称。 */
  name: string;
  /** 当前电脑上的素材文件路径。 */
  path: string;
  /** 素材图片宽度。 */
  width: number;
  /** 素材图片高度。 */
  height: number;
    versionIds?: string[];
    manualMask?: string;
    learnedMask?: string;
    sampleCount?: number;
    profileRevision?: string;
    stableVerified?: boolean;
    matchHistory?: Array<{
        at: string;
        scaleX: number;
        scaleY: number;
        method: string;
        reviewed: boolean;
        score: number;
        pixelScore?: number;
        support?: number;
        inliers?: number;
    }>;
  /** 是否已成功验证图片匹配。 */
  calibrated: boolean;
  /** 素材原始截图的参考宽度。 */
  referenceWidth?: number;
  /** 素材原始截图的参考高度。 */
  referenceHeight?: number;
  /** 素材原始截图内的有效内容区域，不能借用任务区域。 */
  referenceViewport?: Rect;
  /** 最近一次成功匹配验证时间。 */
  verifiedAt?: string;
  /** 素材创建时间。 */
  createdAt: string;
  /** 素材随任务包导入到本机的时间；本机截取或导入图片的素材没有此字段。 */
  importedAt?: string;
}
export interface DeviceInfo {
    serial: string;
    transportId?: string;
    state: string;
    model: string;
    androidVersion?: string;
    width?: number;
    height?: number;
}
export interface DeviceProfile {
  schemaVersion?: 1;
  serial: string;
  name: string;
  calibration?: Calibration;
}
export interface ScheduleDefinition {
  schemaVersion?: 1;
  id: string;
  name: string;
  taskId: string;
  deviceSerial: string;
  enabled: boolean;
  kind: 'daily' | 'weekly' | 'interval';
  time: string;
  weekdays: number[];
  intervalMinutes: number;
  nextRunAt?: string;
  lastRunAt?: string;
}
export interface Settings {
  /** 配置格式版本。 */
  schemaVersion?: 1;
  /** 自定义 ADB 路径，空值使用内置版本。 */
  adbPath: string;
  /** 预览刷新间隔，单位毫秒。 */
  previewIntervalMs: number;
  /** 历史记录保留天数。 */
  retentionDays: number;
  /** 视觉识别进程数。 */
  visionWorkers: number;
  /** 默认画面来源：按需截图或 scrcpy 视频流。 */
  screenSource: 'screenshot' | 'video';
  /** 视频流采集帧率上限。 */
  streamFps: number;
}
export interface RunRecord {
  schemaVersion?: 1;
  id: string;
  taskId: string;
  taskName: string;
  deviceSerial: string;
  status: string;
  startedAt: string;
  finishedAt?: string;
  /** 当前运行节点，保留串行记录兼容字段。 */
  currentNodeId?: string;
  /** 同时运行或等待设备的节点。 */
  currentNodeIds?: string[];
  /** 主流程与并行分支的最新状态。 */
  activities?: BranchActivity[];
  error?: string;
  steps: number;
}
export interface BranchActivity {
  /** 分支标识，主流程固定为 main。 */
  id: string;
  /** 用户配置的分支名称。 */
  name: string;
  /** 当前所在任务。 */
  taskId: string;
  /** 当前节点。 */
  nodeId: string;
  /** 分支执行状态。 */
  status: string;
}
export interface LogEntry {
  id: string;
  runId: string;
  at: string;
  level: string;
  nodeId?: string;
  message: string;
  data?: any;
}
export interface Frame {
  id: string;
  serial: string;
  path: string;
  dataUrl: string;
  width: number;
  height: number;
  capturedAt: string;
}
export interface UiNode {
  text: string;
  resourceId: string;
  contentDesc: string;
  bounds: Rect;
  className: string;
}
export interface Bootstrap {
    assetFolders: string[];
  tasks: TaskDefinition[];
  assets: AssetDefinition[];
  profiles: DeviceProfile[];
  schedules: ScheduleDefinition[];
  runs: RunRecord[];
  settings: Settings;
    dataDir: string;
    defaultDataDir: string;
    dataDirFromEnvironment: boolean;
  visionReady: boolean;
  visionError?: string | null;
}
export const uid = () => crypto.randomUUID();
export function validIdentifier(value: unknown): value is string {
    return typeof value === 'string' && /^[\p{L}_][\p{L}\p{N}_]*$/u.test(value);
}
export const clone = <T>(value: T): T => JSON.parse(JSON.stringify(value));
export const dateText = (value?: string) =>
  value ? new Date(value).toLocaleString('zh-CN', { hour12: false }) : '—';
export const statusNames: Record<string, string> = {
  queued: '排队中',
  running: '运行中',
  paused: '已暂停',
  pausing: '暂停中',
  pending: '等待开始',
  waitingDevice: '等待设备',
  joining: '等待汇合',
  cancelled: '已取消',
  completed: '已完成',
  failed: '失败',
  stopped: '已停止',
  interrupted: '意外中断',
  device: '已连接',
  offline: '离线',
  unauthorized: '等待授权',
};
export const activeStatus = (status: string) =>
  ['running', 'pausing', 'paused', 'queued'].includes(status);
export const nodeMeta: Record<
  NodeType,
  {
    label: string;
    group: string;
    color: string;
    icon: string;
    description: string;
    defaults: Record<string, any>;
  }
> = {
  screenshot: {
    label: '获取屏幕',
    group: '感知',
    color: 'var(--app-info)',
    icon: 'screen',
    description: '保存当前设备截图',
    defaults: { output: 'screen' },
  },
  match: {
    label: '图片匹配',
    group: '感知',
    color: 'var(--app-info)',
    icon: 'image',
    description: '等待一个或多个模板出现',
    defaults: {
      assetIds: [],
      threshold: 0.85,
      matchMode: 'smart',
      scales: [1],
      output: 'match',
      timeoutMs: 10000,
      pollIntervalMs: 1000,
    },
  },
  ocr: {
    label: '文字识别',
    group: '感知',
    color: 'var(--app-info)',
    icon: 'scan',
    description: '读取中英文、数字与百分比',
    defaults: { output: 'ocr', numeric: true, minConfidence: 0.6, defaultValue: '' },
  },
    smartOcr: {
        label: '智能识别',
        group: '感知',
        color: 'var(--app-info)',
        icon: 'grid',
        description: '从列表自动识别行列，一次读取多个字段',
        defaults: { output: 'table', columns: 0, bindings: [], retries: 0 },
    },
  locate: {
    label: '控件定位',
    group: '感知',
    color: 'var(--app-info)',
    icon: 'target',
    description: '通过 Android 控件树定位',
    defaults: { field: 'text', value: '', contains: false, output: 'target' },
  },
  click: {
    label: '点击',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'pointer',
    description: '点击识别目标或屏幕坐标',
    defaults: {
      target: 'match',
      randomPoint: true,
      consumable: false,
      delayMinMs: null,
      delayMaxMs: null,
    },
  },
  longPress: {
    label: '长按',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'pointer',
    description: '按住目标一定时间',
    defaults: {
      target: 'match',
      durationMs: 500,
      consumable: false,
      delayMinMs: null,
      delayMaxMs: null,
    },
  },
  swipe: {
    label: '滑动',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'move',
    description: '从起点滑动到终点',
    defaults: { x1: 0, y1: 0, x2: 0, y2: 0, durationMs: 400, delayMinMs: null, delayMaxMs: null },
  },
  key: {
    label: '系统按键',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'keyboard',
    description: '返回、主页及其他系统按键',
    defaults: { code: 'BACK' },
  },
  text: {
    label: '文本输入',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'keyboard',
    description: '输入 ADB 支持的基础字符',
    defaults: { text: '' },
  },
  launch: {
    label: '启动应用',
    group: '动作',
    color: 'var(--app-accent)',
    icon: 'play',
    description: '打开指定 Android 应用包',
    defaults: { packageName: '' },
  },
  wait: {
    label: '等待',
    group: '逻辑',
    color: 'var(--app-branch)',
    icon: 'clock',
    description: '等待指定毫秒数',
    defaults: { durationMs: 1000 },
  },
  setVariable: {
    label: '变量计算',
    group: '逻辑',
    color: 'var(--app-branch)',
    icon: 'code',
    description: '计算表达式并保存变量',
    defaults: { name: 'value', expression: '0' },
  },
  condition: {
    label: '条件分支',
    group: '逻辑',
    color: 'var(--app-branch)',
    icon: 'branch',
    description: '根据比较结果选择出口',
    defaults: { expression: 'true' },
  },
  loop: {
    label: '循环',
    group: '逻辑',
    color: 'var(--app-branch)',
    icon: 'repeat',
    description: '按次数或时长执行子流程',
    defaults: { taskId: '', count: 1, durationSecs: 0 },
  },
  subflow: {
    label: '子流程',
    group: '逻辑',
    color: 'var(--app-branch)',
    icon: 'layers',
    description: '复用另一个任务',
    defaults: { taskId: '' },
  },
  parallel: {
    label: '并行开始',
    group: '逻辑',
    color: 'var(--app-warn)',
    icon: 'branch',
    description: '并行执行 2–4 条分支',
    defaults: { branches: [], joinId: '', output: 'parallelResult' },
  },
  join: {
    label: '并行汇合',
    group: '逻辑',
    color: 'var(--app-warn)',
    icon: 'layers',
    description: '等待所有分支完成后继续',
    defaults: { parallelId: '' },
  },
  end: {
    label: '结束',
    group: '逻辑',
    color: 'var(--app-muted)',
    icon: 'stop',
    description: '完成当前流程',
    defaults: { message: '任务完成' },
  },
};
export const handlesFor = (type: NodeType, params: Record<string, any> = {}): string[] =>
  type === 'parallel'
    ? (params.branches || []).map((b: { id: string }) => b.id)
    : type === 'condition'
      ? ['true', 'false', 'error']
      : ['match', 'ocr', 'smartOcr', 'locate'].includes(type)
        ? ['success', 'notFound', 'error']
        : type === 'end'
          ? []
          : ['success', 'error'];
export const handleLabel: Record<string, string> = {
  success: '成功',
  notFound: '未找到',
  true: '满足',
  false: '不满足',
  error: '异常',
};
export function effectiveCapturePolicy(
  task: TaskDefinition,
  defaults: CapturePolicy,
): CapturePolicy {
  return task.capturePolicy || defaults;
}
export function newTask(
  defaults: CapturePolicy = { screenSource: 'screenshot', streamFps: 10 },
): TaskDefinition {
  const id = uid();
  const first = uid();
  return {
    schemaVersion: 1,
    id,
    name: '未命名任务',
    description: '',
    category: 'general',
    capturePolicy: { screenSource: defaults.screenSource, streamFps: defaults.streamFps },
    entryNodeId: first,
    nodes: [
      {
        id: first,
        type: 'screenshot',
        label: '获取屏幕',
        position: { x: 90, y: 110 },
        params: { output: 'screen' },
        breakpoint: false,
      },
    ],
    edges: [],
    variables: {},
    limits: { maxDurationSecs: 1800, maxSteps: 10000, maxConsumables: 0 },
    nodeIntervalMs: 0,
    updatedAt: new Date().toISOString(),
  };
}
