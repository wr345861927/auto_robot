import type { AssetDefinition, TaskDefinition } from './types';
import { assetLabel } from './assetLibrary';

export interface CalibrationIssue {
  /** 问题所属的任务或子流程。 */
  task: TaskDefinition;
  /** 问题节点标识，空值表示任务设置。 */
  nodeId: string;
  /** 问题节点或设置的显示名称。 */
  label: string;
  /** 需要制作方处理的具体原因。 */
  reasons: string[];
}

export interface ReferencedAssets {
  /** 任务闭包内被匹配节点引用的素材，按 id 去重。 */
  assets: AssetDefinition[];
  /** 指向不存在素材的引用数量，用于提示任务包不完整。 */
  missing: number;
}

export function nodeAssetIds(params: Record<string, any>): string[] {
  return [
    ...new Set([
      ...(Array.isArray(params.assetIds) ? params.assetIds : []),
      ...(params.adaptation?.mode === 'anchor' && params.adaptation.assetId
        ? [params.adaptation.assetId]
        : []),
    ]),
  ];
}

/** 收集根任务及其引用子流程中用到的素材，供导出提示与运行警告共用。 */
export function referencedAssets(
  root: TaskDefinition,
  tasks: TaskDefinition[],
  assets: AssetDefinition[],
): ReferencedAssets {
  const visited = new Set<string>();
  const found = new Map<string, AssetDefinition>();
  let missing = 0;
  function visit(task: TaskDefinition) {
    if (visited.has(task.id)) return;
    visited.add(task.id);
    for (const node of task.nodes) {
      for (const id of nodeAssetIds(node.params)) {
        const asset = assets.find((a) => a.id === id);
        if (asset) {
            found.set(asset.id, asset);
            for (const key of asset.versionIds ?? []) {
                const version = assets.find(item => item.id === key);
                if (version) {
                    found.set(key, version);
                } else {
                    missing += 1;
                }
            }
        } else {
            missing += 1;
        }
      }
      if (['subflow', 'loop'].includes(node.type)) {
        const child = tasks.find((t) => t.id === node.params.taskId);
        if (child) visit(child);
      }
    }
  }
  visit(root);
  return { assets: [...found.values()], missing };
}

/** 检查根任务及其引用流程，避免循环引用导致无限遍历。 */
export function calibrationIssues(
  root: TaskDefinition,
  tasks: TaskDefinition[],
  assets: AssetDefinition[],
): CalibrationIssue[] {
  const issues: CalibrationIssue[] = [];
  const visited = new Set<string>();
  const size = root.calibration;
  const hasSize = !!size && size.width > 0 && size.height > 0;
  function visit(task: TaskDefinition) {
    if (visited.has(task.id)) return;
    visited.add(task.id);
    if (
      (task.id === root.id && task.category === 'game' && !hasSize) ||
      (task.calibration &&
        hasSize &&
        (task.calibration.width !== size!.width || task.calibration.height !== size!.height))
    ) {
      issues.push({
        task,
        nodeId: '',
        label: '流程屏幕校准',
        reasons: [
          task.id === root.id
            ? '在任务设置中使用目标设备截图记录屏幕分辨率。'
            : '此流程与根任务的校准分辨率不一致，请在同一设备上重新校准。',
        ],
      });
    }
    for (const node of task.nodes) {
      const p = node.params;
      const reasons: string[] = [];
      if (node.type === 'match' && !p.assetIds?.length)
        reasons.push('尚未选择匹配素材，请截取并验证目标图片。');
      for (const id of nodeAssetIds(p)) {
        const asset = assets.find((a) => a.id === id);
        if (!asset) {
            reasons.push(`素材 ${id} 不存在，请重新选择。`);
        } else if (!asset.calibrated || !asset.verifiedAt) {
            reasons.push(`素材「${assetLabel(asset)}」待校准，请在素材库使用设备截图验证匹配。`);
        }
      }
      if (p.adaptation?.mode === 'anchor') {
        const a = p.adaptation;
        if (
          !a.assetId ||
          !a.referenceRect ||
          a.referenceWidth !== size?.width ||
          a.referenceHeight !== size?.height
        )
          reasons.push('图片锚点未记录或与根任务参考尺寸不同，请在制作设备记录锚点。');
      }
      const fixed =
        node.type === 'swipe' || (['click', 'longPress'].includes(node.type) && p.x !== undefined);
      if ((node.type === 'ocr' || (node.type === 'match' && p.roi) || fixed) && !hasSize)
        reasons.push('根任务尚未校准屏幕分辨率，请先在根任务设置中截图校准。');
      if (node.type === 'ocr') {
        const r = p.roi;
        if (
          !r ||
          ![r.x, r.y, r.width, r.height].every(Number.isFinite) ||
          r.x < 0 ||
          r.y < 0 ||
          r.width <= 0 ||
          r.height <= 0 ||
          (hasSize && (r.x + r.width > size!.width || r.y + r.height > size!.height))
        )
          reasons.push('OCR 区域缺失、无效或超出屏幕，请从设备截图重新框选。');
      }
      if (fixed && hasSize) {
        const points =
          node.type === 'swipe'
            ? [
                [p.x1, p.y1],
                [p.x2, p.y2],
              ]
            : [[p.x, p.y]];
        if (
          points.some(
            ([x, y]) =>
              !Number.isFinite(x) ||
              !Number.isFinite(y) ||
              x < 0 ||
              y < 0 ||
              x >= size!.width ||
              y >= size!.height,
          )
        )
          reasons.push('固定坐标无效或超出屏幕，请重新取点。');
      }
      if (reasons.length) issues.push({ task, nodeId: node.id, label: node.label, reasons });
      if (['subflow', 'loop'].includes(node.type)) {
        const child = tasks.find((t) => t.id === p.taskId);
        if (child) visit(child);
        else
          issues.push({
            task,
            nodeId: node.id,
            label: node.label,
            reasons: ['引用的子流程不存在，请重新选择后检查校准。'],
          });
      }
    }
  }
  visit(root);
  return issues;
}

function validRect(rect: any, width?: number, height?: number): boolean {
  return (
    !!rect &&
    Number.isFinite(width) &&
    Number.isFinite(height) &&
    width! > 0 &&
    height! > 0 &&
    [rect.x, rect.y, rect.width, rect.height].every(Number.isFinite) &&
    rect.x >= 0 &&
    rect.y >= 0 &&
    rect.width > 0 &&
    rect.height > 0 &&
    rect.x + rect.width <= width! &&
    rect.y + rect.height <= height!
  );
}

/** 分享前检查制作方的定位规则与原始素材基准，不限制旧任务在本机运行。 */
export function portableIssues(
  root: TaskDefinition,
  tasks: TaskDefinition[],
  assets: AssetDefinition[],
): CalibrationIssue[] {
  const issues = calibrationIssues(root, tasks, assets);
  const visited = new Set<string>();
  function add(task: TaskDefinition, nodeId: string, label: string, reason: string) {
    const found = issues.find((issue) => issue.task.id === task.id && issue.nodeId === nodeId);
    if (found) {
      if (!found.reasons.includes(reason)) found.reasons.push(reason);
    } else issues.push({ task, nodeId, label, reasons: [reason] });
  }
  const calibration = root.calibration;
  const validSize =
    !!calibration &&
    Number.isFinite(calibration.width) &&
    Number.isFinite(calibration.height) &&
    calibration.width > 0 &&
    calibration.height > 0 &&
    calibration.width <= 16384 &&
    calibration.height <= 16384;
  const calibrationKey = (value: unknown) =>
    JSON.stringify(value, (_key, item) =>
      item && typeof item === 'object' && !Array.isArray(item)
        ? Object.fromEntries(
            Object.keys(item)
              .sort()
              .map((key) => [key, item[key]]),
          )
        : item,
    );
  if ((root.category === 'game' || root.viewportMode === 'blackBars') && !validSize)
    add(root, '', '分享准备', '根任务尚未记录有效的制作设备屏幕尺寸，请在任务设置校准。');
  if (
    root.viewportMode === 'blackBars' &&
    !validRect(calibration?.viewport, calibration?.width, calibration?.height)
  )
    add(root, '', '分享准备', '黑边模式缺少制作设备内容区域，请在根任务设置重新记录屏幕校准。');
  function visit(task: TaskDefinition) {
    if (visited.has(task.id)) return;
    visited.add(task.id);
    if (
      task.calibration &&
      calibration &&
      calibrationKey(task.calibration) !== calibrationKey(calibration)
    )
      add(
        task,
        '',
        '流程屏幕校准',
        '子流程的参考屏幕和内容区域与根任务不一致，请在制作设备按同一基准重新校准。',
      );
    for (const node of task.nodes) {
      const p = node.params;
      const geometry =
        node.type === 'ocr' ||
        (node.type === 'match' && !!p.roi && typeof p.roi === 'object' && !Array.isArray(p.roi)) ||
        node.type === 'swipe' ||
        (['click', 'longPress'].includes(node.type) && p.x !== undefined);
      if (geometry) {
        if (!validSize)
          add(task, node.id, node.label, '根任务缺少有效的制作设备参考尺寸，请在根任务设置校准。');
        const a = p.adaptation;
        if (!a || !['stretch', 'top', 'center', 'bottom', 'layout', 'anchor'].includes(a.mode))
          add(
            task,
            node.id,
            node.label,
            '尚未明确选择跨设备定位方式，请由制作方选择布局、图片锚点或确认整屏比例后保存。',
          );
        else if (
          a.mode === 'layout' &&
          (!['width', 'height'].includes(a.scaleBy) ||
            !['left', 'center', 'right'].includes(a.alignX) ||
            !['top', 'center', 'bottom'].includes(a.alignY))
        )
          add(task, node.id, node.label, '布局规则不完整，请选择缩放依据、水平与垂直对齐方式。');
        if (
          a?.mode === 'anchor' &&
          !validRect(a.referenceRect, a.referenceWidth, a.referenceHeight)
        )
          add(task, node.id, node.label, '图片锚点参考区域无效，请在制作设备重新定位并记录锚点。');
        if (
          node.type === 'match' &&
          p.roi &&
          !validRect(p.roi, calibration?.width, calibration?.height)
        )
          add(task, node.id, node.label, '图片匹配区域无效或超出根任务参考屏幕，请重新框选。');
      }
      for (const id of nodeAssetIds(p)) {
        const asset = assets.find((item) => item.id === id);
        if (!asset) {
            continue;
        }
        if (!asset.calibrated || !asset.verifiedAt?.trim()) {
            add(task, node.id, node.label, `素材「${assetLabel(asset)}」需要制作方完成匹配校准。`);
        }
        if (
          ![asset.referenceWidth, asset.referenceHeight].every(
            (value) => Number.isFinite(value) && value! > 0 && value! <= 16384,
          )
        ) {
            add(task, node.id, node.label, `素材「${assetLabel(asset)}」缺少有效的原始参考尺寸，请在制作设备重新截取并验证。`);
        }
        if (
          (root.viewportMode === 'blackBars' || asset.referenceViewport != null) &&
          !validRect(asset.referenceViewport, asset.referenceWidth, asset.referenceHeight)
        ) {
            add(task, node.id, node.label, `素材「${assetLabel(asset)}」缺少有效的自身原始内容区域，请使用黑边模式在制作设备重新截取并验证，不能借用根任务区域。`);
        }
      }
      if (['subflow', 'loop'].includes(node.type)) {
        const child = tasks.find((item) => item.id === p.taskId);
        if (child) visit(child);
      }
    }
  }
  visit(root);
  if (visited.size > 100)
    add(root, '', '分享准备', '任务包最多包含 100 个流程，请减少引用的子流程。');
  return issues;
}

/** Share/run warnings do not demand recipient calibration; authors choose layout rules. */
export function portabilityWarnings(root: TaskDefinition, tasks: TaskDefinition[]): string[] {
  const visited = new Set<string>();
  const proportional: string[] = [];
  function visit(task: TaskDefinition) {
    if (visited.has(task.id)) return;
    visited.add(task.id);
    for (const node of task.nodes) {
      const p = node.params;
      if (
        (p.roi ||
          node.type === 'swipe' ||
          (['click', 'longPress'].includes(node.type) && p.x !== undefined)) &&
        (!p.adaptation || p.adaptation.mode === 'stretch')
      )
        proportional.push(node.label);
      if (['subflow', 'loop'].includes(node.type)) {
        const child = tasks.find((t) => t.id === p.taskId);
        if (child) visit(child);
      }
    }
  }
  visit(root);
  return proportional.length
    ? [
        `${proportional.length} 个节点仍按整屏比例定位（${proportional.slice(0, 4).join('、')}）。用于不同宽高比前，建议制作方为固定区域选择靠顶、居中、靠底或图片锚点。`,
      ]
    : [];
}
