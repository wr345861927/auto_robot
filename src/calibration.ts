import type { AssetDefinition, TaskDefinition } from './types';

export interface CalibrationIssue {
  task: TaskDefinition;
  nodeId: string;
  label: string;
  reasons: string[];
}

export interface ReferencedAssets {
  /** 任务闭包内被匹配节点引用的素材，按 id 去重。 */
  assets: AssetDefinition[];
  /** 指向不存在素材的引用数量，用于提示任务包不完整。 */
  missing: number;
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
      for (const id of Array.isArray(node.params.assetIds) ? node.params.assetIds : []) {
        const asset = assets.find((a) => a.id === id);
        if (asset) found.set(asset.id, asset);
        else missing += 1;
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
      for (const id of Array.isArray(p.assetIds) ? p.assetIds : []) {
        const asset = assets.find((a) => a.id === id);
        if (!asset) reasons.push(`素材 ${id} 不存在，请重新选择。`);
        else if (!asset.calibrated || !asset.verifiedAt)
          reasons.push(`素材「${asset.name}」待校准，请在素材库使用设备截图验证匹配。`);
      }
      const fixed =
        node.type === 'swipe' || (['click', 'longPress'].includes(node.type) && p.x !== undefined);
      if ((node.type === 'ocr' || fixed) && !hasSize)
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
