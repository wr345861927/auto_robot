import type { NodeDefinition, TaskDefinition } from './types';
import { smartPaths } from './smartOcr';
import { validIdentifier } from './types';

/** 为表达式构建器列出汇合后可读取的分支结果。 */
export function parallelVariablePaths(task: TaskDefinition, saved: TaskDefinition[]): string[] {
  const tasks = new Map([...saved, task].map((item) => [item.id, item]));
  const paths = new Set<string>();
  const aliases = new Map<string, Set<string>>();
  for (const start of task.nodes.filter((node) => node.type === 'parallel')) {
    paths.add(`${start.params.output}.error`);
    for (const branch of start.params.branches || []) {
      const prefix = `${start.params.output}.${branch.name}`;
      const add = (name: string, suffix = '') => {
        paths.add(`${prefix}.${name}${suffix}`);
        const path = `${name}${suffix}`;
        if (name !== start.params.output) {
          const owners = aliases.get(path) || new Set<string>();
          owners.add(`${start.id}:${branch.id}`);
          aliases.set(path, owners);
        }
      };
      const seen = new Set<string>();
      const collect = (node: NodeDefinition) => {
        if (node.type === 'smartOcr') {
            for (const path of smartPaths(node.params)) {
                const dot = path.indexOf('.');
                add(path.slice(0, dot), path.slice(dot));
            }
        } else if (node.params.output && node.type !== 'parallel') {
          for (const field of ['found', 'text', 'number', 'score'])
            add(node.params.output, `.${field}`);
        }
        if (node.type === 'setVariable') add(node.params.name);
        if (node.type === 'loop') add('loopIndex');
        if (['subflow', 'loop'].includes(node.type) && !seen.has(node.params.taskId)) {
          seen.add(node.params.taskId);
          const child = tasks.get(node.params.taskId);
          if (child) {
            Object.keys(child.variables).forEach((name) => add(name));
            child.nodes.forEach(collect);
          }
        }
      };
      const graph = {
        ...task,
        edges: task.edges.filter(
          (edge) => edge.source !== start.id || edge.sourceHandle === branch.id,
        ),
      };
      const ids = regionNodes(graph, start);
      task.nodes.filter((node) => ids.has(node.id)).forEach(collect);
    }
  }
  return [
    ...[...aliases].filter(([, owners]) => owners.size === 1).map(([path]) => path),
    ...paths,
  ];
}

/** 收集并行区域内节点；配对汇合不包含在结果中。 */
export function regionNodes(task: TaskDefinition, start: NodeDefinition): Set<string> {
  const region = new Set<string>();
  const visit = (id: string) => {
    if (id === start.params.joinId || id === start.id || region.has(id)) return;
    region.add(id);
    task.edges.filter((e) => e.source === id).forEach((e) => visit(e.target));
  };
  task.edges.filter((e) => e.source === start.id).forEach((e) => visit(e.target));
  return region;
}

/** 浏览器草稿使用与原生执行相同的并行区域约束。 */
export function parallelErrors(task: TaskDefinition, saved: TaskDefinition[]): string[] {
  const errors = new Set<string>();
  const tasks = new Map([...saved, task].map((t) => [t.id, t]));
  const nodes = new Map(task.nodes.map((n) => [n.id, n]));
  const joins = new Set<string>();
  const occupied = new Set<string>();
  function hasParallel(id: string, seen = new Set<string>()): boolean {
    if (seen.has(id)) return false;
    seen.add(id);
    return (
      tasks
        .get(id)
        ?.nodes.some(
          (n) =>
            n.type === 'parallel' ||
            (['subflow', 'loop'].includes(n.type) && hasParallel(n.params.taskId, seen)),
        ) || false
    );
  }
  for (const node of task.nodes) {
    if (node.type === 'subflow' && node.params.exclusive && hasParallel(node.params.taskId))
      errors.add('独占子流程及其引用不能包含并行节点。');
    if (node.type !== 'parallel') continue;
    const join = nodes.get(node.params.joinId);
    if (!join || join.type !== 'join' || join.params.parallelId !== node.id || joins.has(join.id))
      errors.add('并行开始与汇合必须一一配对。');
    if (join) joins.add(join.id);
    const branches: { id: string; name: string }[] = node.params.branches || [];
    if (branches.length < 2 || branches.length > 4) errors.add('并行执行需要 2–4 条分支。');
    if (!validIdentifier(node.params.output))
      errors.add('并行结果变量仅含文字、数字、下划线，且不能以数字开头。');
    if (
      new Set(branches.map((b) => b.name)).size !== branches.length ||
      branches.some((b) => !validIdentifier(b.name) || b.name === 'error')
    )
      errors.add('分支名称须有效且唯一，不能使用 error。');
    if (
      new Set(branches.map((b) => b.id)).size !== branches.length ||
      branches.some((b) => !b.id || b.id === 'main')
    )
      errors.add('分支 ID 为空、重复或使用保留名称。');
    const union = new Set<string>();
    for (const branch of branches) {
      const entries = task.edges.filter(
        (e) => e.source === node.id && e.sourceHandle === branch.id,
      );
      if (entries.length !== 1) errors.add(`分支 ${branch.name} 必须连接一个入口。`);
      const region = new Set<string>();
      function walk(id: string) {
        if (id === node.params.joinId || region.has(id)) return;
        region.add(id);
        const member = nodes.get(id);
        if (!member) {
          errors.add('并行分支引用不存在的节点。');
          return;
        }
        if (['parallel', 'join', 'end'].includes(member.type)) {
          errors.add('分支不能包含嵌套并行、其他汇合或结束节点。');
          return;
        }
        if (['subflow', 'loop'].includes(member.type) && hasParallel(member.params.taskId))
          errors.add('并行分支引用的子流程不能包含并行节点。');
        const outgoing = task.edges.filter((e) => e.source === id);
        for (const handle of member.type === 'condition' ? ['true', 'false'] : ['success']) {
          if (!outgoing.some((e) => (e.sourceHandle || 'success') === handle))
            errors.add(`${member.label}：${handle} 路径必须连接到汇合。`);
        }
        outgoing.forEach((e) => walk(e.target));
      }
      entries.forEach((e) => walk(e.target));
      for (const id of region) {
        if (occupied.has(id)) errors.add('并行分支不能交叉、共享节点或嵌套。');
        occupied.add(id);
        union.add(id);
        if (task.entryNodeId === id) errors.add('任务入口不能位于分支内部。');
        if (
          task.edges.some(
            (e) =>
              e.target === id &&
              !region.has(e.source) &&
              !(e.source === node.id && e.sourceHandle === branch.id),
          )
        )
          errors.add('禁止从外部或其他分支连入并行分支。');
      }
    }
    if (
      task.edges.some((e) => e.source === node.id && !branches.some((b) => b.id === e.sourceHandle))
    )
      errors.add('并行开始存在未知分支出口。');
    if (
      task.edges.some(
        (e) => e.target === node.params.joinId && e.source !== node.id && !union.has(e.source),
      )
    )
      errors.add('汇合节点不能接收并行区域外部连线。');
  }
  for (const join of task.nodes.filter((n) => n.type === 'join')) {
    if (!joins.has(join.id)) errors.add('汇合节点缺少对应的并行开始。');
    if (task.entryNodeId === join.id) errors.add('汇合节点不能作为任务入口。');
  }
  return [...errors];
}
